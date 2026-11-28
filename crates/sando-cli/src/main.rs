//! `sdo`: builds a server-rendered site, runs it, crawls it into `dist/`,
//! and (in time) reloads it.
//!
//! The app is any program that serves HTTP. `sdo` tells it where to listen
//! (`SANDO_ADDR`) and where its built assets are (`SANDO_ASSETS`), and waits
//! for `[app].ready` to answer 200. Each command finds `Sando.toml` by walking
//! up from the current directory, as cargo finds `Cargo.toml`.

mod app;
mod assets;
mod crawl;

use std::net::SocketAddr;
use std::path::Path;
use std::process::ExitCode;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use sando::config::{Launch, Project};

/// Where `sdo serve` listens when neither `--addr` nor `[serve].addr` says.
const DEFAULT_ADDR: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 3000);

#[derive(Parser)]
#[command(
    name = "sdo",
    version,
    about = "Build, run and prerender a server-rendered site"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate Sando.toml and show what it resolves to.
    Check,
    /// Build the assets and the app, and crawl the app into dist/.
    Build,
    /// Build the assets and the app in release mode, and run it.
    Serve {
        /// The address to listen on, over `[serve].addr` (default 127.0.0.1:3000).
        #[arg(long)]
        addr: Option<SocketAddr>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("sdo: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    let cwd = std::env::current_dir().context("reading the current directory")?;
    let project = Project::discover(&cwd)?;
    match cli.command {
        Command::Check => {
            check(&project, &cwd);
            Ok(ExitCode::SUCCESS)
        }
        Command::Build => {
            let assets = assets::build(&project)?;
            let program = app::build(&project)?;
            let dist = project.root.join("dist");
            let summary = app::with_app(&project, program, &assets, |addr| {
                eprintln!("sdo: crawling http://{addr}");
                crawl::crawl(
                    addr,
                    &project.entries,
                    project.config.site.origin.as_deref(),
                    &dist,
                )
            })?;
            let shown = dist.strip_prefix(&cwd).unwrap_or(&dist);
            println!(
                "Prerendered {} pages and {} assets into {}",
                summary.pages,
                summary.files,
                shown.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Serve { addr } => {
            let addr = addr.or(project.config.serve.addr).unwrap_or(DEFAULT_ADDR);
            let assets = assets::build(&project)?;
            let program = app::build(&project)?;
            app::serve(&project, program, addr, &assets)
        }
    }
}

fn check(project: &Project, cwd: &Path) {
    let file = project.file.strip_prefix(cwd).unwrap_or(&project.file);
    println!("{} is valid", file.display());
    match &project.launch {
        Launch::Cargo { package, bin } => match bin {
            Some(bin) => println!("app: cargo package {package}, binary {bin}"),
            None => println!("app: cargo package {package}"),
        },
        Launch::Command { command, .. } => println!("app: {command}"),
    }
    if !project.locales.is_empty() {
        println!("locales:");
        let width = project
            .locales
            .iter()
            .map(|l| l.code.len())
            .max()
            .unwrap_or(0);
        for locale in &project.locales {
            let place = locale
                .place
                .as_deref()
                .map(|p| format!(" ({p})"))
                .unwrap_or_default();
            let prefix = if locale.prefix.is_empty() {
                "/"
            } else {
                &locale.prefix
            };
            println!(
                "  {:width$}  {}  {}{place}  at {prefix}",
                locale.code, locale.direction, locale.name
            );
        }
    }
    if !project.entries.is_empty() {
        println!("entries: {}", project.entries.join(" "));
    }
    for step in &project.config.steps {
        println!("step: {}", step.name);
    }
}
