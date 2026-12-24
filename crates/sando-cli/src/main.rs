//! `sdo`: runs a server-rendered site as it is developed, and builds it as
//! pages, one binary or a Cloudflare Worker. `sdo new` writes one to start from.
//!
//! The app is any program that serves HTTP. `sdo` tells it where to listen
//! (`SANDO_ADDR`) and where its built assets are (`SANDO_ASSETS`), and waits
//! for `[app].ready` to answer 200. Each command finds `Sando.toml` by walking
//! up from the current directory, as cargo finds `Cargo.toml`.

mod app;
mod assets;
mod build;
mod crawl;
mod dev;
mod headers;
mod new;
mod status;

use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use clap::builder::styling::{AnsiColor, Styles};
use clap::{CommandFactory as _, Parser, Subcommand, ValueHint};
use sando::config::{BuildAs, Launch, Project};

/// Where `sdo dev` and `sdo serve` listen when neither `--addr` nor
/// `Sando.toml` says.
const DEFAULT_ADDR: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 3000);

/// Cargo's colours, so `sdo` reads like the tool it sits beside.
const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().bold())
    .usage(AnsiColor::Green.on_default().bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().bold())
    .valid(AnsiColor::Cyan.on_default().bold())
    .invalid(AnsiColor::Yellow.on_default().bold());

const EXAMPLES: &str = "\
Examples:
  sdo new                        Start a site, choosing its template and deployment
  sdo dev                        Develop, with every change shown in the open pages
  sdo check                      Validate Sando.toml and show what it resolves to
  sdo build                      Prerender the site into dist/
  sdo build --as binary          One file, with the assets inside
  sdo serve --addr 0.0.0.0:8080  Run the release build, reachable from the network
  sdo -C sites/blog serve        Run the site in another directory
  sdo completions zsh > ~/.zfunc/_sdo

Sando.toml is found by walking up from the current directory.";

#[derive(Parser)]
#[command(
    name = "sdo",
    version,
    about = "Build, run and prerender a server-rendered site",
    styles = STYLES,
    after_help = EXAMPLES,
    propagate_version = true
)]
struct Cli {
    /// Run as if started in DIR.
    #[arg(short = 'C', global = true, value_name = "DIR", value_hint = ValueHint::DirPath)]
    dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write a new site: an application, or a static site.
    #[command(after_help = "\
On a terminal, it asks for what the flags leave out. For example:
  sdo new
  sdo new shop --template askamastar
  sdo new site --template static --deploy workers --locales en-GB,fr-FR")]
    New(new::Options),
    /// Build and run the app behind a proxy that brings every change into the
    /// open pages in place.
    Dev {
        /// The address to listen on, over `[dev].addr` (default 127.0.0.1:3000).
        #[arg(long, value_name = "ADDR")]
        addr: Option<SocketAddr>,
    },
    /// Validate Sando.toml and show what it resolves to.
    Check,
    /// Build the site as it is deployed, into dist/.
    Build {
        /// What to build it as, over `[build].as` (default pages).
        #[arg(long = "as", value_name = "KIND")]
        kind: Option<Kind>,
    },
    /// Build the assets and the app in release mode, and run it.
    Serve {
        /// The address to listen on, over `[serve].addr` (default 127.0.0.1:3000).
        #[arg(long, value_name = "ADDR")]
        addr: Option<SocketAddr>,
    },
    /// Print a completion script for a shell to stdout.
    #[command(after_help = "\
Install, for example:
  bash  sdo completions bash > ~/.local/share/bash-completion/completions/sdo
  zsh   sdo completions zsh > ~/.zfunc/_sdo   (with ~/.zfunc on $fpath)
  fish  sdo completions fish > ~/.config/fish/completions/sdo.fish")]
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

/// What `sdo build` makes.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Kind {
    /// Every page and asset as a file, for a static host.
    Pages,
    /// The app as one file, with its assets inside.
    Binary,
    /// The app as a Cloudflare Worker, and its assets.
    Worker,
}

impl From<Kind> for BuildAs {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Pages => Self::Pages,
            Kind::Binary => Self::Binary,
            Kind::Worker => Self::Worker,
        }
    }
}

/// Writes to stdout, treating a reader that has gone (`sdo check | head`) as
/// the end of the output rather than an error: `println!` panics on it, and
/// Rust ignores SIGPIPE, so the shell's usual quiet exit has to be written.
fn print(
    write: impl FnOnce(&mut std::io::StdoutLock<'static>) -> std::io::Result<()>,
) -> anyhow::Result<ExitCode> {
    let mut out = std::io::stdout().lock();
    match write(&mut out).and_then(|()| out.flush()) {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(ExitCode::SUCCESS),
        result => result
            .context("writing to stdout")
            .map(|()| ExitCode::SUCCESS),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            status::error(format_args!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    // Changing directory rather than threading a path through, so cargo, the
    // steps and the app all start where `-C` says, as with `git -C`.
    if let Some(dir) = &cli.dir {
        std::env::set_current_dir(dir).with_context(|| format!("changing to {}", dir.display()))?;
    }
    let discover = || -> anyhow::Result<(PathBuf, Project)> {
        let cwd = std::env::current_dir().context("reading the current directory")?;
        let project = Project::discover(&cwd)?;
        Ok((cwd, project))
    };
    match cli.command {
        Command::New(options) => new::run(options),
        Command::Completions { shell } => {
            let mut script = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "sdo", &mut script);
            print(|out| out.write_all(&script))
        }
        Command::Dev { addr } => {
            let (_, project) = discover()?;
            let addr = addr.or(project.config.dev.addr).unwrap_or(DEFAULT_ADDR);
            dev::run(project, addr)
        }
        Command::Check => {
            let (cwd, project) = discover()?;
            print(|out| check(out, &project, &cwd))
        }
        Command::Build { kind } => {
            let (cwd, project) = discover()?;
            let kind = kind.map_or(project.config.build.kind, BuildAs::from);
            let made = build::build(&project, kind, &cwd)?;
            print(|out| writeln!(out, "{made}"))
        }
        Command::Serve { addr } => {
            let (_, project) = discover()?;
            let addr = addr.or(project.config.serve.addr).unwrap_or(DEFAULT_ADDR);
            let (assets, _) = assets::build(&project)?;
            let program = app::build(&project)?;
            app::serve(&project, program, addr, &assets)
        }
    }
}

/// What the configuration resolves to, for a person to read.
fn check(out: &mut impl Write, project: &Project, cwd: &Path) -> std::io::Result<()> {
    let file = project.file.strip_prefix(cwd).unwrap_or(&project.file);
    writeln!(out, "{} is valid", file.display())?;
    match &project.launch {
        Launch::Cargo { package, bin, args } => {
            write!(out, "app: cargo package {package}")?;
            if let Some(bin) = bin {
                write!(out, ", binary {bin}")?;
            }
            if !args.is_empty() {
                write!(out, ", run with {}", args.join(" "))?;
            }
            writeln!(out)?;
        }
        Launch::Command { command, .. } => writeln!(out, "app: {command}")?,
    }
    if !project.locales.is_empty() {
        writeln!(out, "locales:")?;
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
            writeln!(
                out,
                "  {:width$}  {}  {}{place}  at {prefix}",
                locale.code, locale.direction, locale.name
            )?;
        }
    }
    let built = match project.config.build.kind {
        BuildAs::Pages => "pages",
        BuildAs::Binary => "one binary, with the assets inside",
        BuildAs::Worker => "a Cloudflare Worker",
    };
    writeln!(out, "built as: {built}")?;
    if !project.entries.is_empty() {
        writeln!(out, "entries: {}", project.entries.join(" "))?;
    }
    if !project.not_found.is_empty() {
        writeln!(out, "not found: {}", project.not_found.join(" "))?;
    }
    for step in &project.config.steps {
        writeln!(out, "step: {}", step.name)?;
    }
    Ok(())
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn the_command_line_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn completions_name_every_subcommand() {
        let mut script = Vec::new();
        clap_complete::generate(
            clap_complete::Shell::Zsh,
            &mut Cli::command(),
            "sdo",
            &mut script,
        );
        let script = String::from_utf8(script).expect("a completion script is text");
        for name in ["new", "dev", "check", "build", "serve", "completions"] {
            assert!(script.contains(name), "the zsh completions name {name}");
        }
    }

    #[test]
    fn dir_is_accepted_before_and_after_the_subcommand() {
        for args in [
            ["sdo", "-C", "site", "check"],
            ["sdo", "check", "-C", "site"],
        ] {
            let cli = Cli::try_parse_from(args).expect("-C parses in either position");
            assert_eq!(cli.dir.as_deref(), Some(Path::new("site")));
        }
    }
}

/// mimalloc is faster than the system allocator (musl's especially) when
/// threads allocate at once, and returns freed memory to the system.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
