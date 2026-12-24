//! A stand-in app for the end-to-end tests: the test binary itself, run
//! again by `[app].command` as a small static file server. It is an app
//! `sdo` did not build, which holds `sdo` to its contract with no other
//! toolchain installed, and it misbehaves on request: it ignores a signal,
//! writes down the signal that stopped it, quits after one request, holds an
//! address that no second instance can, or takes its time to stop.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::time::Duration;

use signal_hook::consts::{SIGINT, SIGTERM};

const SIGNALS: [(&str, i32); 2] = [("SIGINT", SIGINT), ("SIGTERM", SIGTERM)];

/// An address for a program the test starts. Its port is below those the
/// kernel gives out by itself, or a connection another test makes could take
/// it before the program does.
pub fn free_addr() -> SocketAddr {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = 20_000 + (std::process::id() % 500) as u16 * 20;
    loop {
        let port = first + NEXT.fetch_add(1, Ordering::Relaxed);
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        if TcpListener::bind(addr).is_ok() {
            return addr;
        }
    }
}

/// How long one that drains takes once its event streams are closed.
pub const LINGER: Duration = Duration::from_millis(700);

/// The event streams open, each of which is `/events`.
static STREAMS: AtomicUsize = AtomicUsize::new(0);

/// How the stand-in behaves.
#[derive(Default)]
pub struct Stub<'a> {
    /// The directory it serves, relative to `Sando.toml`; empty for that
    /// directory itself.
    pub dir: &'a str,
    /// Signals it exits on, after writing the signal's name to `signal`.
    pub record: &'a [&'a str],
    /// Signals it ignores.
    pub ignore: &'a [&'a str],
    /// Whether it exits after answering one request.
    pub once: bool,
    /// An address it holds beside its own, so that a second one cannot start.
    pub hold: Option<SocketAddr>,
    /// A header of every answer.
    pub header: &'a str,
    /// Whether a signal stops it only once its event streams are closed, and
    /// [`LINGER`] after that, as a server that shuts down gracefully does.
    pub drain: bool,
}

impl Stub<'_> {
    /// The `[app].command` that runs it.
    pub fn command(&self) -> String {
        let exe = std::env::current_exe().expect("the test binary's path");
        format!(
            "STUB_DIR='{}' STUB_RECORD='{}' STUB_IGNORE='{}' STUB_ONCE='{}' STUB_HOLD='{}' STUB_HEADER='{}' STUB_DRAIN='{}' exec '{}' stub::app --exact --ignored --quiet",
            self.dir,
            self.record.join(","),
            self.ignore.join(","),
            if self.once { "1" } else { "" },
            self.hold.map(|addr| addr.to_string()).unwrap_or_default(),
            self.header,
            if self.drain { "1" } else { "" },
            exe.display(),
        )
    }
}

#[test]
#[ignore = "the stand-in app, which the end-to-end tests run"]
fn app() {
    let Ok(addr) = std::env::var("SANDO_ADDR") else {
        return;
    };
    let var = |name| std::env::var(name).unwrap_or_default();
    let signals = |name| {
        var(name)
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| {
                SIGNALS
                    .iter()
                    .find(|(n, _)| *n == s)
                    .expect("a known signal")
                    .1
            })
            .collect::<Vec<_>>()
    };
    let (record, ignore) = (signals("STUB_RECORD"), signals("STUB_IGNORE"));
    if !record.is_empty() || !ignore.is_empty() {
        let mut caught = signal_hook::iterator::Signals::new(record.iter().chain(&ignore))
            .expect("registering signal handlers");
        std::thread::spawn(move || {
            for signal in caught.forever() {
                if record.contains(&signal) {
                    let (name, _) = SIGNALS
                        .iter()
                        .find(|(_, s)| *s == signal)
                        .expect("a signal it registered");
                    std::fs::write("signal", name).expect("writing the signal's name");
                    std::process::exit(0);
                }
            }
        });
    }
    if !var("STUB_DRAIN").is_empty() {
        let mut caught = signal_hook::iterator::Signals::new([SIGINT, SIGTERM])
            .expect("registering signal handlers");
        std::thread::spawn(move || {
            caught.forever().next();
            while STREAMS.load(Ordering::Relaxed) > 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(LINGER);
            std::process::exit(0);
        });
    }
    let dir = match var("STUB_DIR") {
        dir if dir.is_empty() => ".".to_owned(),
        dir => dir,
    };
    let _held = match var("STUB_HOLD") {
        hold if hold.is_empty() => None,
        hold => Some(TcpListener::bind(hold).expect("binding the address it holds")),
    };
    let listener = TcpListener::bind(&addr).expect("binding SANDO_ADDR");
    for stream in listener.incoming().flatten() {
        if !var("STUB_ONCE").is_empty() {
            answer(&stream, Path::new(&dir));
            return;
        }
        let dir = dir.clone();
        std::thread::spawn(move || answer(&stream, Path::new(&dir)));
    }
}

/// Answers one request as most static file servers do: a file, typed by its
/// extension; a directory's `index.html`; a redirect for a directory asked
/// for without its slash; 404 for anything else, with its `404.html` if it
/// has one.
fn answer(stream: &TcpStream, dir: &Path) {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut header = String::new();
    while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
        header.clear();
    }
    let mut words = request.split_whitespace();
    let method = words.next().unwrap_or_default();
    let raw = words
        .next()
        .and_then(|target| target.split(['?', '#']).next())
        .unwrap_or("/");
    if raw == "/events" {
        STREAMS.fetch_add(1, Ordering::Relaxed);
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: here\n\n";
        let mut out = stream;
        let _ = out.write_all(head.as_bytes());
        // Nothing more is asked on it, so this returns once it is closed.
        let _ = reader.read_line(&mut request);
        STREAMS.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    let decoded = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
    let mut path = dir.join(decoded.trim_start_matches('/'));
    let (status, header, body) = if path.is_dir() && !raw.ends_with('/') {
        (
            "301 Moved Permanently",
            format!("Location: {raw}/\r\n"),
            Vec::new(),
        )
    } else {
        if path.is_dir() {
            path.push("index.html");
        }
        match std::fs::read(&path) {
            Ok(body) => ("200 OK", format!("Content-Type: {}\r\n", kind(&path)), body),
            Err(_) => match std::fs::read(dir.join("404.html")) {
                Ok(body) => (
                    "404 Not Found",
                    "Content-Type: text/html\r\n".to_owned(),
                    body,
                ),
                Err(_) => ("404 Not Found", String::new(), b"Not Found".to_vec()),
            },
        }
    };
    let every = match std::env::var("STUB_HEADER") {
        Ok(every) if !every.is_empty() => format!("{every}\r\n"),
        _ => String::new(),
    };
    let mut out = stream;
    let head = format!(
        "HTTP/1.1 {status}\r\n{header}{every}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = out.write_all(head.as_bytes());
    if method != "HEAD" {
        let _ = out.write_all(&body);
    }
}

fn kind(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}
