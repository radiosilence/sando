//! One running copy of the app under `sdo dev`. A change starts a new one on
//! a fresh port beside the old, and the proxy switches once it is ready, so
//! the app runs under the same contract as with `sdo serve`, one process
//! group at a time per instance.
//!
//! Its output passes through to sdo's, and the last lines are kept, so an
//! app that fails to start shows why in the page as well as the terminal.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::time::Instant;

use super::Failure;
use crate::app::{PROBE_INTERVAL, Program, READY_TIMEOUT, probe};

/// How long a process group has after each signal before the next.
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
pub struct Groups(Arc<Mutex<Started>>);

#[derive(Default)]
struct Started {
    running: HashSet<Pid>,
    /// Whether `sdo dev` is exiting, after which nothing starts.
    closed: bool,
}

impl Groups {
    fn lock(&self) -> std::sync::MutexGuard<'_, Started> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts `command` as a group of its own.
    pub fn spawn(&self, command: &mut Command) -> io::Result<(Child, Pid)> {
        // Held until the group is in the set, so that one is never started
        // unseen as the rest are stopped.
        let mut started = self.lock();
        if started.closed {
            return Err(io::Error::other("sdo is exiting"));
        }
        let child = command.process_group(0).spawn()?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(Pid::from_raw)
            .ok_or_else(|| io::Error::other("it exited as it started"))?;
        started.running.insert(group);
        Ok((child, group))
    }

    pub fn remove(&self, group: Pid) {
        self.lock().running.remove(&group);
    }

    /// Stops each group left, and lets no other start.
    pub async fn stop(&self) {
        let left: Vec<_> = {
            let mut started = self.lock();
            started.closed = true;
            started.running.drain().collect()
        };
        stop(&left).await;
    }
}

/// SIGTERM to each of `groups`, and SIGKILL if any of their processes is still
/// there after [`STOP_TIMEOUT`]. Returns once none is.
pub async fn stop(groups: &[Pid]) {
    for signal in [Signal::SIGTERM, Signal::SIGKILL] {
        for group in groups {
            signal_group(*group, signal);
        }
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            if !groups.iter().any(|group| killpg(*group, None).is_ok()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Instance {
    /// Starts the app on a free loopback port and waits for `ready` to
    /// answer 200, or for `abandoned` to be set.
    pub async fn start(
        root: &Path,
        program: &Program,
        assets: &Path,
        ready: &str,
        label: &str,
        groups: Groups,
        abandoned: &watch::Receiver<bool>,
    ) -> Result<Self, Failure> {
        let failed = |title: String, detail: String| Failure { title, detail };
        let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|e| failed(format!("Finding a free port: {e}"), String::new()))?;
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
            .current_dir(root)
            .env("SANDO_ADDR", addr.to_string())
            .env("SANDO_ASSETS", assets)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (mut child, group) = groups
            .spawn(&mut command)
            .map_err(|e| failed(format!("Starting the app: {e}"), String::new()))?;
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
        match instance.wait_ready(ready, abandoned).await {
            Ok(()) => Ok(instance),
            Err(title) => {
                let detail = instance.last_words().await;
                instance.stop(Signal::SIGINT).await;
                Err(Failure { title, detail })
            }
        }
    }

    async fn wait_ready(
        &self,
        ready: &str,
        abandoned: &watch::Receiver<bool>,
    ) -> Result<(), String> {
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if *abandoned.borrow() {
                return Err(format!("The app changed before {ready} answered"));
            }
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
    /// that does not stop, and the same to whatever it left in its group, which
    /// may be what holds its port. Returns once nothing is left.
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
        stop(&[self.group]).await;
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
