//! Building the app for `sdo dev`: a debug build, its diagnostics printed as
//! cargo prints them and kept for the page, and cargo's answer to whether it
//! compiled anything. When it compiled nothing, the change was to a file the
//! app reads as it runs, and the app is restarted from the same binary.

use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use sando::config::{Launch, Project};
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};

use super::{Failure, plain};
use crate::app::{Program, one_binary};

/// How many lines of cargo's own output are kept for a failure it explains
/// there rather than in a diagnostic (a build script's panic).
const TAIL: usize = 40;

pub struct Built {
    pub program: Program,
    /// Whether anything was compiled: a new binary rather than the old one.
    pub compiled: bool,
}

/// One line of cargo's JSON messages, read leniently.
#[derive(Deserialize)]
struct Message {
    reason: String,
    target: Option<Target>,
    executable: Option<PathBuf>,
    fresh: Option<bool>,
    message: Option<Diagnostic>,
    success: Option<bool>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct Diagnostic {
    level: String,
    rendered: Option<String>,
}

/// Builds the app, whose package is at `dir` when cargo builds it.
pub async fn build(project: &Project, dir: Option<&Path>, loud: bool) -> Result<Built, Failure> {
    match &project.launch {
        Launch::Cargo { package, bin, args } => {
            cargo(project, package, dir, bin.as_deref(), args, loud).await
        }
        Launch::Command { command, build } => {
            if let Some(build) = build {
                let mut shell = tokio::process::Command::new("sh");
                shell.arg("-c").arg(build).current_dir(&project.root);
                let (status, tail) = run(shell, None, Echo::Labelled).await?;
                if !status.success() {
                    return Err(Failure {
                        title: format!("app.build failed ({status})"),
                        detail: tail,
                    });
                }
            }
            Ok(Built {
                program: Program::Shell(command.clone()),
                compiled: true,
            })
        }
    }
}

async fn cargo(
    project: &Project,
    package: &str,
    dir: Option<&Path>,
    bin: Option<&str>,
    args: &[String],
    loud: bool,
) -> Result<Built, Failure> {
    let mut command =
        tokio::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    // Its output is read here and passed on, so cargo cannot see the
    // terminal to decide on colour for itself.
    let colour = std::io::stderr().is_terminal();
    let format = if colour {
        "--message-format=json-diagnostic-rendered-ansi"
    } else {
        "--message-format=json"
    };
    command.args(["build", format]).current_dir(&project.root);
    // By where it is: something it depends on can have the same name.
    match dir {
        Some(dir) => command.arg("--manifest-path").arg(dir.join("Cargo.toml")),
        None => command.args(["-p", package]),
    };
    if let Some(bin) = bin {
        command.args(["--bin", bin]);
    }
    if colour {
        command.arg("--color=always");
    }

    let mut binaries = Vec::new();
    let mut compiled = false;
    let mut errors = Vec::new();
    let mut succeeded = false;
    let (status, tail) = run(
        command,
        Some(&mut |line: &str| {
            let Ok(message) = serde_json::from_str::<Message>(line) else {
                return;
            };
            match message.reason.as_str() {
                "compiler-message" => {
                    let Some(diagnostic) = message.message else {
                        return;
                    };
                    let Some(rendered) = diagnostic.rendered else {
                        return;
                    };
                    let _ = std::io::stderr().lock().write_all(rendered.as_bytes());
                    if diagnostic.level.starts_with("error") {
                        errors.push(plain(rendered.trim_end()));
                    }
                }
                "compiler-artifact" => {
                    if message.fresh == Some(false) {
                        compiled = true;
                    }
                    if let (Some(target), Some(executable)) = (message.target, message.executable)
                        && target.kind.iter().any(|k| k == "bin")
                        && bin.is_none_or(|b| b == target.name)
                    {
                        binaries.push((target.name, executable));
                    }
                }
                "build-finished" => succeeded = message.success == Some(true),
                _ => {}
            }
        }),
        if loud { Echo::Raw } else { Echo::Quiet },
    )
    .await?;
    if !status.success() || !succeeded {
        // Held back while the build ran; a build script's panic, say, is
        // explained only there.
        if !loud && errors.is_empty() {
            let _ = writeln!(std::io::stderr().lock(), "{tail}");
        }
        return Err(Failure {
            title: "cargo build failed".into(),
            detail: if errors.is_empty() {
                tail
            } else {
                errors.join("\n\n")
            },
        });
    }
    let program = one_binary(binaries, package).map_err(|error| Failure {
        title: format!("{error:#}"),
        detail: String::new(),
    })?;
    Ok(Built {
        program: Program::Binary(program, args.to_vec()),
        compiled,
    })
}

/// How a build's own output reaches sdo's stderr.
#[derive(Clone, Copy)]
enum Echo {
    /// As it comes: cargo's lines, which read as sdo's do.
    Raw,
    /// Not at all: kept for a failure.
    Quiet,
    /// Under the name `build`.
    Labelled,
}

/// Runs `command` and returns its status with the last lines of its output.
/// Its stdout is handed line by line to `messages`, for cargo's JSON;
/// without one it is shown as `echo` says, as its stderr is.
async fn run(
    mut command: tokio::process::Command,
    mut messages: Option<&mut (dyn FnMut(&str) + Send)>,
    echo: Echo,
) -> Result<(std::process::ExitStatus, String), Failure> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| Failure {
        title: format!("Starting the build: {error}"),
        detail: String::new(),
    })?;
    let stderr = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(pass_on(stderr, echo)));
    let mut tail = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        // Read as bytes, so a line that is not UTF-8 is shown as best it can
        // be rather than ending the reading, which would leave the command
        // blocked on a full pipe.
        let mut reader = BufReader::new(stdout);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let text = String::from_utf8_lossy(&raw);
            let text = text.trim_end_matches(['\n', '\r']);
            match messages.as_mut() {
                Some(messages) => {
                    messages(text);
                    // cargo's messages are JSON; anything else is for a person.
                    if !text.starts_with('{') {
                        tail.push(plain(text));
                    }
                }
                None => {
                    show(text, echo);
                    tail.push(plain(text));
                }
            }
        }
    }
    let status = child.wait().await.map_err(|error| Failure {
        title: format!("Waiting for the build: {error}"),
        detail: String::new(),
    })?;
    if let Some(stderr) = stderr
        && let Ok(lines) = stderr.await
    {
        tail.extend(lines);
    }
    let start = tail.len().saturating_sub(TAIL);
    Ok((status, tail[start..].join("\n")))
}

fn show(line: &str, echo: Echo) {
    match echo {
        Echo::Raw => {
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
        Echo::Quiet => {}
        Echo::Labelled => crate::status::labelled("build", line),
    }
}

/// Shows a stream as `echo` says, returning its last lines.
async fn pass_on(from: impl AsyncRead + Unpin, echo: Echo) -> Vec<String> {
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    let mut kept = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return kept,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\n', '\r']);
        show(text, echo);
        kept.push(plain(text));
        if kept.len() > TAIL {
            kept.remove(0);
        }
    }
}
