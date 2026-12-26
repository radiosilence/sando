//! `sdo`: runs a server-rendered site as it is developed, and builds it as
//! pages, one binary or a Cloudflare Worker. `sdo new` writes one to start from.
//!
//! The app is any program that serves HTTP. `sdo` tells it where to listen
//! (`SANDO_ADDR`) and where its built assets are (`SANDO_ASSETS`), and waits
//! for `[app].ready` to answer 200. Each command finds `Sando.toml` by walking
//! up from the current directory, as cargo finds `Cargo.toml`.

mod ahead;
mod app;
mod assets;
mod build;
mod crawl;
mod dev;
mod headers;
mod listen;
mod new;
mod routes;
mod status;
mod upgrade;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, bail};
use clap::builder::styling::{AnsiColor, Styles};
use clap::{CommandFactory as _, Parser, Subcommand, ValueHint};
use routes::Edit;
use sando::config::{BuildAs, Launch, Project};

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
  sdo dev --port 8080            The same, on another port
  sdo check                      Validate Sando.toml and show what it resolves to
  sdo routes                     Write the module of the routes, and list them
  sdo upgrade                    Move to the latest askamastar and sando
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
    Dev(listen::Listen),
    /// Validate Sando.toml and show what it resolves to.
    Check,
    /// Write the module of an askamastar site's routes from their files, and
    /// list them.
    #[command(after_help = "\
A file is named for the address of its page, as in TanStack Router:
  routes/index.rs            /
  routes/books/$slug.rs      /books/{slug}
  routes/books/$slug/-by.rs  no address: something that page needs
  routes/__root.rs           what every page has around it

The module is routes.rs, beside the directory. An empty file becomes a page,
and one that was moved gets the address of its new name. `sdo dev` does the
same at every change.")]
    Routes {
        /// Directories of routes, instead of the one that `[routes].dir` names.
        #[arg(value_name = "DIR", value_hint = ValueHint::DirPath)]
        dirs: Vec<PathBuf>,
        /// Write nothing, and fail if something would have to be.
        #[arg(long)]
        check: bool,
    },
    /// Move the repository to the latest askamastar, askama_datastar,
    /// koan-kit-web, sando and sdo, and check that it compiles.
    #[command(after_help = "\
It needs no Sando.toml. Every Cargo.toml, Cargo.lock and mise.toml of the
repository is moved, but for dependencies on a path or on git, and `latest`.

With --check it exits with 0 when nothing is behind, 3 when something is, and 1
when it could not tell.")]
    Upgrade {
        /// Say what is behind, and change nothing.
        #[arg(long)]
        check: bool,
    },
    /// Build the site as it is deployed, into dist/.
    Build {
        /// What to build it as, over `[build].as` (default pages).
        #[arg(long = "as", value_name = "KIND")]
        kind: Option<Kind>,
    },
    /// Build the assets and the app in release mode, and run it.
    Serve(listen::Listen),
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
        Command::Dev(listen) => {
            let (_, project) = discover()?;
            dev::run(project, listen)
        }
        Command::Check => {
            let (cwd, project) = discover()?;
            let routes = find_routes(&project, Edit::Nothing)?;
            print(|out| check(out, &project, routes.as_ref(), &cwd))
        }
        Command::Routes { dirs, check } => {
            let edit = if check { Edit::Nothing } else { Edit::Files };
            let mut found = Vec::new();
            if dirs.is_empty() {
                let (_, project) = discover()?;
                let Some(done) = find_routes(&project, edit)? else {
                    bail!(
                        "{} has no [routes] table, which says where the routes are",
                        routes::shown(&project.file)
                    );
                };
                found.push(done);
            }
            for dir in &dirs {
                // `.` has no name, and what is around a directory is looked for above it.
                let dir = dir.canonicalize().unwrap_or_else(|_| dir.clone());
                found.push(run_routes(&dir, edit)?);
            }
            print(|out| found.iter().try_for_each(|done| list(out, &done.routes)))
        }
        Command::Upgrade { check } => upgrade::run(check),
        Command::Build { kind } => {
            let (cwd, project) = discover()?;
            find_routes(&project, Edit::Module)?;
            let kind = kind.map_or(project.config.build.kind, BuildAs::from);
            let made = build::build(&project, kind, &cwd)?;
            print(|out| writeln!(out, "{made}"))
        }
        Command::Serve(listen) => {
            let (_, project) = discover()?;
            let Some(listener) = listen.bind(project.config.serve.addr)? else {
                return Ok(ExitCode::FAILURE);
            };
            // Settled before the build, which takes a while, but not held
            // through it: a port that accepts connections says the app is up.
            let addr = listener.local_addr().context("reading the address")?;
            drop(listener);
            find_routes(&project, Edit::Module)?;
            let (assets, _) = assets::build(&project)?;
            let program = app::build(&project)?;
            app::serve(&project, program, addr, &assets)
        }
    }
}

/// The site's routes, if `Sando.toml` says where they are, with their module as
/// `edit` leaves it.
fn find_routes(project: &Project, edit: Edit) -> anyhow::Result<Option<routes::Done>> {
    let routes = project.config.routes.as_ref();
    routes
        .map(|routes| run_routes(&project.root.join(&routes.dir), edit))
        .transpose()
}

fn run_routes(dir: &Path, edit: Edit) -> anyhow::Result<routes::Done> {
    let done = routes::run(dir, edit);
    let written = match &done {
        Ok(done) => &done.written,
        Err(problems) => &problems.written,
    };
    for (path, _) in written {
        status::say("Wrote", routes::shown(path));
    }
    let done = done?;
    done.warnings.iter().for_each(status::warn);
    Ok(done)
}

/// Each route on a line: its method, its address, its file and what answers.
fn list(out: &mut impl Write, routes: &[routes::Listed]) -> std::io::Result<()> {
    let width = |of: fn(&routes::Listed) -> &str| routes.iter().map(|r| of(r).len()).max();
    let address = width(|route| &route.address).unwrap_or_default();
    let file = width(|route| &route.file).unwrap_or_default();
    routes.iter().try_for_each(|route| {
        writeln!(
            out,
            "{:4}  {:address$}  {:file$}  {}",
            route.method, route.address, route.file, route.answer
        )
    })
}

/// What the configuration resolves to, for a person to read.
fn check(
    out: &mut impl Write,
    project: &Project,
    routes: Option<&routes::Done>,
    cwd: &Path,
) -> std::io::Result<()> {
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
    if let (Some(config), Some(done)) = (&project.config.routes, routes) {
        let count = status::plural(done.routes.len(), "route", "routes");
        writeln!(out, "routes: {count} in {}", config.dir)?;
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
        for command in Cli::command().get_subcommands() {
            let name = command.get_name();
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
