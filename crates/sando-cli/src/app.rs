//! Building the app and running it under the contract: `SANDO_ADDR`,
//! `SANDO_ASSETS`, readiness on `[app].ready`, and signals passed through.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use sando::config::{Launch, Project};
use serde::Deserialize;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

/// How long a started app has to answer its readiness path. blit's debug
/// build takes 2.3 s, nearly all of it typesetting; a release build of the
/// same is near instant, so this only catches an app that will never answer.
const READY_TIMEOUT: Duration = Duration::from_secs(60);

/// Between readiness probes. The app is another process with no way to say
/// it is listening but answering, so asking is the only signal there is.
const PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// A built app, ready to start.
pub enum Program {
    Binary(PathBuf),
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
        Launch::Cargo { package, bin } => {
            cargo_build(&project.root, package, bin.as_deref()).map(Program::Binary)
        }
        Launch::Command { command, build } => {
            if let Some(build) = build {
                eprintln!("sdo: building: {build}");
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

/// `cargo build --release` for the package, reading the binary's path from
/// cargo's messages rather than guessing at the target directory.
fn cargo_build(root: &Path, package: &str, bin: Option<&str>) -> anyhow::Result<PathBuf> {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .args([
            "build",
            "--release",
            "--message-format=json-render-diagnostics",
            "-p",
            package,
        ])
        .current_dir(root)
        .stdout(Stdio::piped());
    if let Some(bin) = bin {
        command.args(["--bin", bin]);
    }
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
/// passing SIGINT and SIGTERM on.
///
/// The app runs in a process group of its own, so a Ctrl-C at the terminal
/// reaches `sdo` alone and the app receives each signal exactly once, from
/// here, along with anything it started.
pub fn serve(
    project: &Project,
    program: Program,
    addr: SocketAddr,
    assets: &Path,
) -> anyhow::Result<ExitCode> {
    let mut command = match program {
        Program::Binary(path) => Command::new(path),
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
        .process_group(0);

    let mut signals = Signals::new([SIGINT, SIGTERM]).context("installing signal handlers")?;
    let mut child = command.spawn().context("starting the app")?;
    let group = Pid::from_raw(i32::try_from(child.id()).context("the app's process id")?);
    let handle = signals.handle();
    let forwarder = std::thread::spawn(move || {
        for signal in signals.forever() {
            let signal = if signal == SIGINT {
                Signal::SIGINT
            } else {
                Signal::SIGTERM
            };
            // The group is gone once the app has exited, which is not an error.
            let _ = killpg(group, signal);
        }
    });

    let ready = &project.config.app.ready;
    let outcome = wait_ready(&mut child, addr, ready).map(|()| {
        eprintln!("sdo: serving http://{addr}");
    });
    if outcome.is_err() {
        let _ = killpg(group, Signal::SIGTERM);
    }
    let status = child.wait().context("waiting for the app")?;
    handle.close();
    let _ = forwarder.join();
    outcome?;

    // A signal sdo passed on is how the app was asked to stop, so exiting on
    // it is success.
    use std::os::unix::process::ExitStatusExt as _;
    Ok(match (status.code(), status.signal()) {
        (Some(0), _) => ExitCode::SUCCESS,
        (Some(code), _) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        (None, Some(signal)) if signal == SIGINT || signal == SIGTERM => ExitCode::SUCCESS,
        (None, _) => ExitCode::FAILURE,
    })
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
fn probe(addr: SocketAddr, path: &str) -> Option<u16> {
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
