//! Building the app and running it under the contract: `SANDO_ADDR`,
//! `SANDO_ASSETS`, readiness on `[app].ready`, and signals passed through.
//!
//! `sdo` killed by SIGKILL cannot pass anything on, so the app keeps running:
//! ending it with its parent needs `PR_SET_PDEATHSIG` from an unsafe
//! `pre_exec`, which the workspace forbids, and exists only on Linux.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use sando::config::{Launch, Project};
use serde::Deserialize;
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

/// How long a started app has to answer its readiness path. blit's debug
/// build takes 2.3 s, nearly all of it typesetting; a release build of the
/// same is near instant, so this only catches an app that will never answer.
pub const READY_TIMEOUT: Duration = Duration::from_secs(60);

/// Between readiness probes. The app is another process with no way to say
/// it is listening but answering, so asking is the only signal there is.
pub const PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// A built app, ready to start.
#[derive(Clone)]
pub enum Program {
    /// A binary and its arguments.
    Binary(PathBuf, Vec<String>),
    Shell(String),
}

/// One line of cargo's `--message-format=json` output, read leniently: only
/// the fields used here, whatever else a newer cargo adds.
#[derive(Deserialize)]
struct Message {
    reason: String,
    target: Option<Target>,
    executable: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

/// Builds the app in release mode.
pub fn build(project: &Project) -> anyhow::Result<Program> {
    match &project.launch {
        Launch::Cargo { package, bin, args } => {
            let binary = cargo_build(&project.root, package, bin.as_deref(), &[])?;
            Ok(Program::Binary(binary, args.clone()))
        }
        Launch::Command { command, build } => {
            if let Some(build) = build {
                crate::status::say("Building", build);
                let status = Command::new("sh")
                    .arg("-c")
                    .arg(build)
                    .current_dir(&project.root)
                    .status()
                    .context("starting app.build")?;
                if !status.success() {
                    bail!("app.build failed ({status})");
                }
            }
            Ok(Program::Shell(command.clone()))
        }
    }
}

pub fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// `cargo build --release` for the package, reading the binary's path from
/// cargo's messages rather than guessing at the target directory. The binary
/// carries what is in the directories `embed` names, each by the variable that
/// tells its build script.
pub fn cargo_build(
    root: &Path,
    package: &str,
    bin: Option<&str>,
    embed: &[(&str, &Path)],
) -> anyhow::Result<PathBuf> {
    // By its id: something it depends on can have the same name.
    let id = find_package(root, package)?.id;
    let mut command = cargo();
    command
        .args([
            "build",
            "--release",
            "--message-format=json-render-diagnostics",
            "-p",
            &id,
        ])
        .current_dir(root)
        .stdout(Stdio::piped());
    if let Some(bin) = bin {
        command.args(["--bin", bin]);
    }
    command.envs(embed.iter().copied());
    let mut child = command.spawn().context("starting cargo")?;
    let stdout = child.stdout.take().context("cargo's stdout")?;

    let mut binaries = Vec::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.context("reading cargo's output")?;
        let Ok(message) = serde_json::from_str::<Message>(&line) else {
            continue;
        };
        if message.reason != "compiler-artifact" {
            continue;
        }
        if let (Some(target), Some(executable)) = (message.target, message.executable)
            && target.kind.iter().any(|k| k == "bin")
            && bin.is_none_or(|b| b == target.name)
        {
            binaries.push((target.name, executable));
        }
    }
    let status = child.wait().context("waiting for cargo")?;
    if !status.success() {
        bail!("cargo build failed ({status})");
    }
    one_binary(binaries, package)
}

/// A package, as cargo describes it.
#[derive(Deserialize)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// What `cargo -p` takes for this package and no other.
    pub id: String,
    manifest_path: PathBuf,
    pub repository: Option<String>,
}

impl Package {
    pub fn dir(&self) -> anyhow::Result<&Path> {
        let dir = self.manifest_path.parent();
        dir.with_context(|| format!("the directory of {}", self.manifest_path.display()))
    }
}

/// The package `name`, in the workspace `root` is in.
pub fn find_package(root: &Path, name: &str) -> anyhow::Result<Package> {
    packages(root, &["--no-deps"])?
        .into_iter()
        .find(|package| package.name == name)
        .with_context(|| format!("cargo metadata lists no package {name}"))
}

/// The packages of the workspace `root` is in and, unless `--no-deps` is among
/// `args`, all that they depend on.
pub fn packages(root: &Path, args: &[&str]) -> anyhow::Result<Vec<Package>> {
    #[derive(Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }
    let output = cargo()
        .args(["metadata", "--format-version", "1"])
        .args(args)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .context("running cargo metadata")?;
    if !output.status.success() {
        bail!("cargo metadata failed ({})", output.status);
    }
    let metadata: Metadata =
        serde_json::from_slice(&output.stdout).context("reading cargo metadata")?;
    Ok(metadata.packages)
}

/// The one binary cargo built, of those it named (name, path).
pub fn one_binary(mut binaries: Vec<(String, PathBuf)>, package: &str) -> anyhow::Result<PathBuf> {
    match binaries.len() {
        1 => Ok(binaries.remove(0).1),
        0 => bail!("cargo built no binary for package {package}"),
        _ => {
            let names: Vec<_> = binaries.iter().map(|(name, _)| name.as_str()).collect();
            bail!(
                "package {package} has several binaries ({}); choose one with app.bin",
                names.join(", ")
            )
        }
    }
}

/// Starts the app, waits for it to be ready, then waits for it to exit,
/// passing SIGINT, SIGTERM, SIGHUP and SIGQUIT on.
pub fn serve(
    project: &Project,
    program: Program,
    addr: SocketAddr,
    assets: &Path,
) -> anyhow::Result<ExitCode> {
    // Readiness asks the address, so anything that took it during the build
    // would pass for the app.
    drop(crate::listen::claim(addr).with_context(|| format!("listening on {addr}"))?);
    let mut app = Started::spawn(project, program, addr, assets)?;
    let outcome = run(
        &mut app.child,
        app.group,
        addr,
        &project.config.app.ready,
        &app.forwarded,
    );
    app.finish();
    outcome
}

/// Starts the app on a free loopback port, waits for it to be ready, runs
/// `work` against its address and stops it, however `work` ends: SIGINT to
/// its group, then SIGTERM and SIGKILL, each after [`STOP_TIMEOUT`], for
/// whatever has not stopped.
///
/// A signal to `sdo` meanwhile is passed on as `serve` passes it, and the
/// work then fails as `interrupted`.
pub fn with_app<T>(
    project: &Project,
    program: Program,
    assets: &Path,
    work: impl FnOnce(SocketAddr) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    // A port the kernel chose and released. Another process could take it
    // before the app binds it; readiness would then fail rather than pass,
    // since that process does not answer `[app].ready` with 200 by chance.
    let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .context("finding a free port on loopback")?;
    let mut app = Started::spawn(project, program, addr, assets)?;
    let outcome = match wait_ready(&mut app.child, addr, &project.config.app.ready) {
        Ok(()) => work(addr),
        Err(error) => Err(error),
    };
    // SIGINT says the work is done. SIGTERM asks a service to drain, and the
    // standard (§7) has it serve on for an ingress to drop its endpoint, which
    // nothing here needs; Ctrl-C skips that. SIGTERM, then SIGKILL, follow for
    // an app that does not stop on SIGINT.
    let stopped = stop(
        &mut app.child,
        app.group,
        &[Signal::SIGINT, Signal::SIGTERM],
    );
    let interrupted = app.forwarded.load(Ordering::SeqCst);
    app.finish();
    if interrupted {
        bail!("interrupted");
    }
    let value = outcome?;
    stopped?;
    Ok(value)
}

/// A running app with `sdo`'s signals passed on to its process group.
///
/// The app runs in a process group of its own, so a Ctrl-C at the terminal
/// reaches `sdo` alone and the app receives each signal exactly once, from
/// here, along with anything it started. Its stdin is not the terminal: a
/// background process group reading or configuring the terminal is stopped
/// by SIGTTIN or SIGTTOU.
struct Started {
    child: Child,
    group: Pid,
    /// Whether a signal has been passed on.
    forwarded: Arc<AtomicBool>,
    handle: signal_hook::iterator::Handle,
    forwarder: std::thread::JoinHandle<()>,
}

impl Started {
    fn spawn(
        project: &Project,
        program: Program,
        addr: SocketAddr,
        assets: &Path,
    ) -> anyhow::Result<Self> {
        let mut command = match program {
            Program::Binary(path, args) => {
                let mut command = Command::new(path);
                command.args(args);
                command
            }
            Program::Shell(script) => {
                let mut command = Command::new("sh");
                command.arg("-c").arg(script);
                command
            }
        };
        command
            .current_dir(&project.root)
            .env("SANDO_ADDR", addr.to_string())
            .env("SANDO_ASSETS", assets)
            .stdin(Stdio::null())
            .process_group(0);

        let mut signals = Signals::new(FORWARDED).context("installing signal handlers")?;
        let child = command.spawn().context("starting the app")?;
        let group = Pid::from_raw(i32::try_from(child.id()).context("the app's process id")?);
        let forwarded = Arc::new(AtomicBool::new(false));
        let handle = signals.handle();
        let forwarder = std::thread::spawn({
            let forwarded = Arc::clone(&forwarded);
            move || {
                for signal in signals.forever() {
                    let Ok(signal) = Signal::try_from(signal) else {
                        continue;
                    };
                    forwarded.store(true, Ordering::SeqCst);
                    // The group is gone once the app has exited, which is not an error.
                    let _ = killpg(group, signal);
                }
            }
        });
        Ok(Self {
            child,
            group,
            forwarded,
            handle,
            forwarder,
        })
    }

    /// Stops passing signals on.
    fn finish(self) {
        self.handle.close();
        let _ = self.forwarder.join();
    }
}

/// Signals passed on to the app's group. One of these ending the app is how
/// it was asked to stop, so exiting on it is success.
const FORWARDED: [i32; 4] = [SIGINT, SIGTERM, SIGHUP, SIGQUIT];

/// How long the app's group has to exit after each signal before the next.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

fn run(
    child: &mut Child,
    group: Pid,
    addr: SocketAddr,
    ready: &str,
    forwarded: &AtomicBool,
) -> anyhow::Result<ExitCode> {
    let target = probe_addr(addr);
    if let Err(error) = wait_ready(child, target, ready) {
        // An app a forwarded signal ended was asked to stop, not failing.
        if forwarded.load(Ordering::SeqCst)
            && let Some(status) = child.try_wait().context("checking on the app")?
        {
            let _ = killpg(group, Signal::SIGTERM);
            return Ok(exit_code(status));
        }
        crate::status::error(format_args!("{error:#}"));
        stop(child, group, &[Signal::SIGTERM])?;
        return Ok(ExitCode::FAILURE);
    }
    if target == addr {
        crate::status::say("Serving", format_args!("http://{addr}"));
    } else {
        crate::status::say(
            "Serving",
            format_args!("http://{target} (listening on {addr})"),
        );
    }

    let status = child.wait().context("waiting for the app")?;
    // Whatever the app started and left behind goes with it.
    let _ = killpg(group, Signal::SIGTERM);
    Ok(exit_code(status))
}

/// sdo's exit for the app's: its code, or success for a signal sdo passed on.
fn exit_code(status: ExitStatus) -> ExitCode {
    match (status.code(), status.signal()) {
        (Some(code), _) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        (None, Some(signal)) if FORWARDED.contains(&signal) => ExitCode::SUCCESS,
        (None, _) => ExitCode::FAILURE,
    }
}

/// Signals to the app's group in turn, each given [`STOP_TIMEOUT`] to empty
/// it before the next, then SIGKILL to whatever is left. Returns the app's
/// status.
fn stop(child: &mut Child, group: Pid, signals: &[Signal]) -> anyhow::Result<ExitStatus> {
    let mut status = None;
    for &signal in signals {
        let _ = killpg(group, signal);
        if stopped_within(child, group, &mut status)? {
            return finished(child, status);
        }
    }
    let _ = killpg(group, Signal::SIGKILL);
    finished(child, status)
}

/// Whether the app has exited and its group is empty within [`STOP_TIMEOUT`].
/// Neither can be waited on with a timeout, so both are polled: the app until
/// it exits, the group (by signal 0, once the app is reaped) until it is empty.
fn stopped_within(
    child: &mut Child,
    group: Pid,
    status: &mut Option<ExitStatus>,
) -> anyhow::Result<bool> {
    let deadline = Instant::now() + STOP_TIMEOUT;
    loop {
        if status.is_none() {
            *status = child.try_wait().context("checking on the app")?;
        }
        if status.is_some() && killpg(group, None).is_err() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(PROBE_INTERVAL);
    }
}

fn finished(child: &mut Child, status: Option<ExitStatus>) -> anyhow::Result<ExitStatus> {
    match status {
        Some(status) => Ok(status),
        None => child.wait().context("waiting for the app"),
    }
}

/// Where readiness is asked. An unspecified address (`0.0.0.0`, `::`) is one
/// to listen on, not to connect to, so it is asked on the loopback address of
/// the same family.
pub fn probe_addr(addr: SocketAddr) -> SocketAddr {
    match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), addr.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), addr.port())
        }
        _ => addr,
    }
}

fn wait_ready(child: &mut Child, addr: SocketAddr, path: &str) -> anyhow::Result<()> {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().context("checking on the app")? {
            bail!("the app exited ({status}) before {path} answered on {addr}");
        }
        match probe(addr, path) {
            Some(200) => return Ok(()),
            Some(status) if Instant::now() >= deadline => {
                bail!(
                    "{path} answered {status}, not 200, for {}s",
                    READY_TIMEOUT.as_secs()
                )
            }
            None if Instant::now() >= deadline => {
                bail!(
                    "nothing answered on {addr} within {}s",
                    READY_TIMEOUT.as_secs()
                )
            }
            _ => std::thread::sleep(PROBE_INTERVAL),
        }
    }
}

/// The status of `GET path`, or `None` when nothing answers. A request by
/// hand rather than an HTTP client: one line out and one line back.
pub fn probe(addr: SocketAddr, path: &str) -> Option<u16> {
    let timeout = Duration::from_secs(2);
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut head = [0; 12];
    stream.read_exact(&mut head).ok()?;
    let head = std::str::from_utf8(&head).ok()?;
    head.strip_prefix("HTTP/1.")?.get(2..5)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unspecified_address_is_probed_on_loopback_of_its_family() {
        let any4: SocketAddr = "0.0.0.0:3000".parse().expect("an address");
        let any6: SocketAddr = "[::]:3000".parse().expect("an address");
        let given: SocketAddr = "192.0.2.1:3000".parse().expect("an address");
        assert_eq!(probe_addr(any4).to_string(), "127.0.0.1:3000");
        assert_eq!(probe_addr(any6).to_string(), "[::1]:3000");
        assert_eq!(
            probe_addr(given),
            given,
            "a given address is probed as it is"
        );
    }
}
