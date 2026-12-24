//! `sdo serve` end to end. On the example site: the configuration becomes
//! constants, the app builds in release mode, answers on the address given,
//! serves the staged assets and stops on SIGTERM. On sites whose app is a
//! shell command: how sdo starts, watches and stops the app's process group.
//!
//! The example is built into a target directory of its own: the test's cargo
//! holds the workspace's, and a release build of the example there would
//! wait on that lock forever.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod stub;

use stub::{Stub, free_addr};

/// A cold release build of the example and its dependencies, on a slow runner.
const BUILD_TIMEOUT: Duration = Duration::from_secs(900);

/// Stops sdo when the test ends, however it ends, so a failed assertion
/// leaves neither sdo nor the app running: SIGTERM, which sdo passes on to
/// the app, then SIGKILL if sdo has not exited within [`STOP_TIMEOUT`].
struct Guard(Child);

/// Longer than sdo gives the app between SIGTERM and SIGKILL.
const STOP_TIMEOUT: Duration = Duration::from_secs(15);

impl Drop for Guard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        signal(&self.0, "TERM");
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn signal(child: &Child, name: &str) {
    let sent = Command::new("kill")
        .args([&format!("-{name}"), &child.id().to_string()])
        .status()
        .expect("running kill");
    assert!(sent.success(), "kill -{name} failed");
}

fn get(addr: SocketAddr, path: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connecting to the app");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("setting a read timeout");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .expect("sending a request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("reading the response");
    let status = response
        .get(9..12)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {response:?}"));
    (status, response)
}

#[test]
fn serve_builds_and_runs_the_example_until_sigterm() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let addr = free_addr();

    let mut sdo = Guard(
        Command::new(env!("CARGO_BIN_EXE_sdo"))
            .args(["serve", "--addr", &addr.to_string()])
            .current_dir(workspace.join("examples/minimal"))
            .env("CARGO_TARGET_DIR", workspace.join("target/e2e"))
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo"),
    );

    let stderr = sdo.0.stderr.take().expect("sdo's stderr");
    let (ready, serving) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            if line.trim_start().starts_with("Serving http") {
                ready.send(()).ok();
            }
        }
    });
    if serving.recv_timeout(BUILD_TIMEOUT).is_err() {
        panic!("sdo never said it was serving; its output is above");
    }

    let (status, page) = get(addr, "/");
    assert_eq!(status, 200, "the source locale is at /: {page}");
    assert!(
        page.contains(r#"<html lang="en-GB" dir="ltr">"#),
        "the page carries the locale's code and direction: {page}"
    );
    assert!(
        page.contains("https://example.com/"),
        "[site].origin reached the app: {page}"
    );

    let (status, page) = get(addr, "/ar-EG/");
    assert_eq!(status, 200, "another locale is under its prefix: {page}");
    assert!(
        page.contains(r#"dir="rtl""#),
        "Arabic runs right to left: {page}"
    );
    assert!(page.contains("العربية"), "the name came from CLDR: {page}");

    let (status, robots) = get(addr, "/robots.txt");
    assert_eq!(status, 200, "the staged assets are served: {robots}");

    signal(&sdo.0, "TERM");
    let status = sdo.0.wait().expect("waiting for sdo");
    assert!(
        status.success(),
        "sdo passes SIGTERM on and exits cleanly: {status}"
    );
    assert!(
        TcpStream::connect(addr).is_err(),
        "the app stopped with sdo"
    );
}

/// A site in a temporary directory whose app is the shell command `command`.
fn command_site(command: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(
        dir.path().join("Sando.toml"),
        format!("[app]\ncommand = {command:?}\n"),
    )
    .expect("writing Sando.toml");
    dir
}

/// `sdo serve` on `site` at `addr`, with each line of its stderr (the app's
/// included) sent on. Its stdin is a pipe held open, as a terminal would be.
fn serve(site: &Path, addr: SocketAddr) -> (Guard, mpsc::Receiver<String>) {
    let mut sdo = Guard(
        Command::new(env!("CARGO_BIN_EXE_sdo"))
            .args(["serve", "--addr", &addr.to_string()])
            .current_dir(site)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo"),
    );
    let stderr = sdo.0.stderr.take().expect("sdo's stderr");
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            send.send(line).ok();
        }
    });
    (sdo, lines)
}

/// Waits up to `timeout` for a line of `lines` containing `text`.
fn expect_line(lines: &mpsc::Receiver<String>, text: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) if line.contains(text) => return line,
            Ok(_) => continue,
            Err(_) => panic!("no line containing {text:?} within {timeout:?}; the output is above"),
        }
    }
}

/// Waits up to `timeout` for sdo to exit.
fn exit_within(sdo: &mut Guard, timeout: Duration) -> std::process::ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = sdo.0.try_wait().expect("checking on sdo") {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "sdo did not exit within {timeout:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every line sdo wrote, once it has exited.
fn rest(lines: &mpsc::Receiver<String>) -> Vec<String> {
    lines
        .recv_timeout(Duration::from_secs(5))
        .into_iter()
        .chain(lines.try_iter())
        .collect()
}

/// Whether a process `pid` is running, waiting up to five seconds for it to
/// stop.
fn stops(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let alive = Command::new("kill")
            .args(["-0", pid])
            .stderr(Stdio::null())
            .status()
            .expect("running kill");
        if !alive.success() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// A shell fragment that starts a process outside the app's own command
/// (`trap` gives it a disposition for SIGTERM), writes its pid to
/// `straggler.pid`, and waits until it has.
fn straggler(trap: &str) -> String {
    format!(
        "sh -c '{trap} echo $$ > straggler.pid; exec sleep 60' & \
         while [ ! -s straggler.pid ]; do sleep 0.05; done; "
    )
}

#[test]
fn a_port_already_in_use_is_refused_before_the_app_starts() {
    let taken = TcpListener::bind("127.0.0.1:0").expect("binding a port");
    let addr = taken.local_addr().expect("the bound address");
    let site = command_site("echo started >&2; exec sleep 60");
    let (mut sdo, lines) = serve(site.path(), addr);
    let status = exit_within(&mut sdo, Duration::from_secs(10));
    let lines = rest(&lines);
    assert!(!status.success(), "sdo fails: {status}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("{addr} is already in use; `--port "))),
        "the error names the address and a port that is free: {lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l == "started"),
        "the app never started: {lines:?}"
    );
}

#[test]
fn the_port_refuses_connections_until_the_app_listens() {
    let site = command_site("exec sleep 60");
    std::fs::write(
        site.path().join("Sando.toml"),
        "[app]\nbuild = \"echo building >&2; sleep 3\"\ncommand = \"exec sleep 60\"\n",
    )
    .expect("writing Sando.toml");
    let addr = free_addr();
    let (_sdo, lines) = serve(site.path(), addr);
    expect_line(&lines, "building", Duration::from_secs(10));
    assert!(
        TcpStream::connect(addr).is_err(),
        "nothing accepts a connection during the build"
    );
}

#[test]
fn the_app_does_not_read_sdos_stdin() {
    let site = command_site("cat; echo stdin closed >&2; exec sleep 60");
    let (_sdo, lines) = serve(site.path(), free_addr());
    expect_line(&lines, "stdin closed", Duration::from_secs(10));
}

#[test]
fn a_signal_before_the_app_is_ready_stops_it_without_an_error() {
    let site = command_site("echo started >&2; exec sleep 60");
    let (mut sdo, lines) = serve(site.path(), free_addr());
    expect_line(&lines, "started", Duration::from_secs(10));
    signal(&sdo.0, "HUP");
    let status = exit_within(&mut sdo, Duration::from_secs(10));
    let lines = rest(&lines);
    assert!(status.success(), "the app stopped as asked: {status}");
    assert!(
        !lines.iter().any(|l| l.contains("exited")),
        "no readiness error: {lines:?}"
    );
}

#[test]
fn an_app_that_fails_readiness_has_its_group_stopped() {
    let site = command_site(&format!("{}exit 3", straggler("trap \"\" TERM;")));
    let (mut sdo, lines) = serve(site.path(), free_addr());
    expect_line(&lines, "the app exited", Duration::from_secs(10));
    assert!(
        matches!(sdo.0.try_wait(), Ok(None)),
        "the error is printed before the group is stopped"
    );
    let status = exit_within(&mut sdo, Duration::from_secs(30));
    assert_eq!(status.code(), Some(1), "sdo fails: {status}");
    let pid = std::fs::read_to_string(site.path().join("straggler.pid")).expect("the pid");
    assert!(
        stops(pid.trim()),
        "a process ignoring SIGTERM is killed with the group"
    );
}

#[test]
fn whatever_the_app_leaves_behind_is_stopped_after_it_exits() {
    // The stand-in answers the readiness probe, then exits.
    let app = Stub {
        once: true,
        ..Stub::default()
    }
    .command();
    let site = command_site(&format!("{}{app}", straggler("")));
    std::fs::write(site.path().join("index.html"), "Home").expect("writing a page");
    let (mut sdo, lines) = serve(site.path(), free_addr());
    expect_line(&lines, "Serving http", Duration::from_secs(10));
    let status = exit_within(&mut sdo, Duration::from_secs(10));
    assert!(status.success(), "sdo exits as the app did: {status}");
    let pid = std::fs::read_to_string(site.path().join("straggler.pid")).expect("the pid");
    assert!(stops(pid.trim()), "the app's leftover process is stopped");
}
