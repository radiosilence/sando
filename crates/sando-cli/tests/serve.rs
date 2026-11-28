//! `sdo serve` on the example site, end to end: the configuration becomes
//! constants, the app builds in release mode, answers on the address given,
//! serves the staged assets and stops on SIGTERM.
//!
//! The example is built into a target directory of its own: the test's cargo
//! holds the workspace's, and a release build of the example there would
//! wait on that lock forever.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// A cold release build of the example and its dependencies, on a slow runner.
const BUILD_TIMEOUT: Duration = Duration::from_secs(900);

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
    let addr = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("finding a free port");

    let mut sdo = Command::new(env!("CARGO_BIN_EXE_sdo"))
        .args(["serve", "--addr", &addr.to_string()])
        .current_dir(workspace.join("examples/minimal"))
        .env("CARGO_TARGET_DIR", workspace.join("target/e2e"))
        .stderr(Stdio::piped())
        .spawn()
        .expect("starting sdo");

    let stderr = sdo.stderr.take().expect("sdo's stderr");
    let (ready, serving) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            if line.starts_with("sdo: serving") {
                ready.send(()).ok();
            }
        }
    });
    if serving.recv_timeout(BUILD_TIMEOUT).is_err() {
        sdo.kill().ok();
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

    let killed = Command::new("kill")
        .args(["-TERM", &sdo.id().to_string()])
        .status()
        .expect("sending SIGTERM");
    assert!(killed.success(), "kill -TERM failed");
    let status = sdo.wait().expect("waiting for sdo");
    assert!(
        status.success(),
        "sdo passes SIGTERM on and exits cleanly: {status}"
    );
    assert!(
        TcpStream::connect(addr).is_err(),
        "the app stopped with sdo"
    );
}
