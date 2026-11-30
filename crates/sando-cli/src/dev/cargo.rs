//! Building the app for `sdo dev`: a debug build, its diagnostics printed as
//! cargo prints them and kept for the page, and cargo's answer to whether it
//! compiled anything. When it compiled nothing, the change was to a file the
//! app reads as it runs, and the app is restarted from the same binary.

use std::io::{IsTerminal as _, Write as _};
use std::path::PathBuf;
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

pub async fn build(project: &Project) -> Result<Built, Failure> {
    match &project.launch {
        Launch::Cargo { package, bin } => cargo(project, package, bin.as_deref()).await,
        Launch::Command { command, build } => {
            if let Some(build) = build {
                let mut shell = tokio::process::Command::new("sh");
                shell.arg("-c").arg(build).current_dir(&project.root);
                let (status, tail) = run(shell, None).await?;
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

async fn cargo(project: &Project, package: &str, bin: Option<&str>) -> Result<Built, Failure> {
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
    command
        .args(["build", format, "-p", package])
        .current_dir(&project.root);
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
    )
    .await?;
    if !status.success() || !succeeded {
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
        program: Program::Binary(program),
        compiled,
    })
}

/// Runs `command` and returns its status with the last lines of its output.
/// Its stderr is passed on to sdo's. Its stdout is handed line by line to
/// `messages`, for cargo's JSON; without one it is passed on as well.
async fn run(
    mut command: tokio::process::Command,
    mut messages: Option<&mut (dyn FnMut(&str) + Send)>,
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
        .map(|stderr| tokio::spawn(pass_on(stderr)));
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
                    let _ = writeln!(std::io::stderr().lock(), "{text}");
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

/// Copies a stream to sdo's stderr, returning its lines.
async fn pass_on(from: impl AsyncRead + Unpin) -> Vec<String> {
    let mut reader = BufReader::new(from);
    let mut line = Vec::new();
    let mut kept = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => return kept,
            Ok(_) => {}
        }
        let _ = std::io::stderr().lock().write_all(&line);
        kept.push(plain(String::from_utf8_lossy(&line).trim_end()));
        if kept.len() > TAIL {
            kept.remove(0);
        }
    }
}
