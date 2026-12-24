//! One running copy of the app under `sdo dev`. A change starts a new one on
//! a fresh port beside the old, and the proxy switches once it is ready, so
//! the app runs under the same contract as with `sdo serve`, one process
//! group at a time per instance.
//!
//! Its output passes through to sdo's, and the last lines are kept, so an
//! app that fails to start shows why in the page as well as the terminal.

use std::collections::{HashSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::sync::watch;
use tokio::time::Instant;

use super::Failure;
use crate::app::{PROBE_INTERVAL, Program, READY_TIMEOUT, probe};

/// How long an instance being replaced has after each signal before the
/// next. Nothing waits on it, but a test harness or a terminal does.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// How many lines of the app's output are kept for the page.
const TAIL: usize = 60;

/// How long an app's output is waited for after it exits. Its pipes close
/// with it, unless something it started keeps them open.
const DRAIN: Duration = Duration::from_millis(500);

pub struct Instance {
    pub addr: SocketAddr,
    group: Pid,
    /// How the process ended, once it has.
    exited: watch::Receiver<Option<String>>,
    output: Tail,
    /// The tasks copying its stdout and stderr, which end with the pipes.
    readers: Vec<tokio::task::JoinHandle<()>>,
    groups: Groups,
}

/// Process groups started and not yet stopped (instances, steps' `dev`
/// commands), so that what is still running when `sdo dev` exits is stopped
/// too.
#[derive(Clone, Default)]
pub struct Groups(Arc<Mutex<HashSet<Pid>>>);

impl Groups {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<Pid>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, group: Pid) {
        self.lock().insert(group);
    }

    pub fn remove(&self, group: Pid) {
        self.lock().remove(&group);
    }

    /// SIGTERM to each group left.
    pub fn kill(&self) {
        for group in self.lock().drain() {
            signal_group(group, Signal::SIGTERM);
        }
    }
}

impl Instance {
    /// Starts the app on a free loopback port and waits for `ready` to
    /// answer 200.
    pub async fn start(
        root: &Path,
        program: &Program,
        assets: &Path,
        ready: &str,
        label: &str,
        groups: Groups,
    ) -> Result<Self, Failure> {
        let failed = |title: String, detail: String| Failure { title, detail };
        let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|e| failed(format!("Finding a free port: {e}"), String::new()))?;
        let mut command = match program {
            Program::Binary(path, args) => {
                let mut command = tokio::process::Command::new(path);
                command.args(args);
                command
            }
            Program::Shell(script) => {
                let mut command = tokio::process::Command::new("sh");
                command.arg("-c").arg(script);
                command
            }
        };
        command
            .current_dir(root)
            .env("SANDO_ADDR", addr.to_string())
            .env("SANDO_ASSETS", assets)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = command
            .spawn()
            .map_err(|e| failed(format!("Starting the app: {e}"), String::new()))?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(Pid::from_raw)
            .ok_or_else(|| failed("The app exited as it started".into(), String::new()))?;
        groups.add(group);
        let output = Tail::default();
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            readers.push(tokio::spawn(
                output.clone().forward(stdout, label.to_owned()),
            ));
        }
        if let Some(stderr) = child.stderr.take() {
            readers.push(tokio::spawn(
                output.clone().forward(stderr, label.to_owned()),
            ));
        }
        let (exit, exited) = watch::channel(None);
        tokio::spawn(async move {
            let how = match child.wait().await {
                Ok(status) => status.to_string(),
                Err(error) => error.to_string(),
            };
            let _ = exit.send(Some(how));
        });
        let mut instance = Self {
            addr,
            group,
            exited,
            output,
            readers,
            groups,
        };
        match instance.wait_ready(ready).await {
            Ok(()) => Ok(instance),
            Err(title) => {
                let detail = instance.last_words().await;
                instance.stop(Signal::SIGINT).await;
                Err(Failure { title, detail })
            }
        }
    }

    async fn wait_ready(&self, ready: &str) -> Result<(), String> {
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Some(how) = self.exited.borrow().clone() {
                return Err(format!("The app exited ({how}) before {ready} answered"));
            }
            let (addr, path) = (self.addr, ready.to_owned());
            let status = tokio::task::spawn_blocking(move || probe(addr, &path))
                .await
                .ok()
                .flatten();
            match status {
                Some(200) => return Ok(()),
                Some(status) if Instant::now() >= deadline => {
                    return Err(format!(
                        "{ready} answered {status}, not 200, for {}s",
                        READY_TIMEOUT.as_secs()
                    ));
                }
                None if Instant::now() >= deadline => {
                    return Err(format!(
                        "Nothing answered on {addr} within {}s",
                        READY_TIMEOUT.as_secs()
                    ));
                }
                _ => tokio::time::sleep(PROBE_INTERVAL).await,
            }
        }
    }

    /// Resolves with how the process ended, if it ever does.
    pub fn exited(&self) -> watch::Receiver<Option<String>> {
        self.exited.clone()
    }

    /// The app's last lines of output, once what it wrote as it exited has
    /// been read: the panic or error that ended it is usually the last.
    pub async fn last_words(&mut self) -> String {
        if self.exited.borrow().is_some() {
            let deadline = Instant::now() + DRAIN;
            for reader in self.readers.drain(..) {
                let _ = tokio::time::timeout_at(deadline, reader).await;
            }
        }
        self.output.text()
    }

    /// Stops the app: `first` to its group, then SIGTERM and SIGKILL for one
    /// that does not stop, and SIGTERM to whatever it left in its group.
    /// An instance being replaced gets SIGINT first, which skips a drain:
    /// nothing routes to it any more.
    pub async fn stop(mut self, first: Signal) {
        for signal in [first, Signal::SIGTERM, Signal::SIGKILL] {
            signal_group(self.group, signal);
            let ended = self.exited.wait_for(Option::is_some);
            if tokio::time::timeout(STOP_TIMEOUT, ended).await.is_ok() {
                break;
            }
        }
        signal_group(self.group, Signal::SIGTERM);
        self.groups.remove(self.group);
    }
}

/// `signal` to `group` if it still has a member. An empty group's ID can be
/// taken by a new process group, which this would otherwise reach.
fn signal_group(group: Pid, signal: Signal) {
    if killpg(group, None).is_ok() {
        let _ = killpg(group, signal);
    }
}

/// The last [`TAIL`] lines of an app's output.
#[derive(Clone, Default)]
struct Tail(Arc<Mutex<VecDeque<String>>>);

impl Tail {
    /// Copies `from` to sdo's stderr line by line under the app's name,
    /// keeping each.
    async fn forward(self, from: impl AsyncRead + Unpin, label: String) {
        let mut lines = BufReader::new(from);
        let mut line = Vec::new();
        loop {
            line.clear();
            match lines.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&line);
            crate::status::labelled(&label, &text);
            let mut tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if tail.len() == TAIL {
                tail.pop_front();
            }
            tail.push_back(super::plain(text.trim_end()));
        }
    }

    fn text(&self) -> String {
        let tail = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        tail.iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }
}
