//! `sdo new`: writes a site to start from.
//!
//! What it writes is this repository's own examples, which CI builds, so a
//! template cannot fall behind without a check failing. `templates/` holds
//! links to them, and beside them what a site has and an example does not. A
//! site is layers of whole files, each over the last: what every site has, its
//! template, and that template's own for the deployment, the state and the look.
//! Within a file, the lines between `sdo-new: <names>` and `sdo-new: end` are
//! kept when one of the names was chosen, and a file with none left is not
//! written. What a layer has under `merge/` goes into the TOML file of that name
//! rather than over it.
//!
//! Without a directory, a template or a deployment, it asks a terminal for all
//! that the flags leave out. Anywhere else it names the one that is missing.

use std::collections::BTreeMap;
use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context as _, bail, ensure};
use askama_gettext::{Forms, Syntax, extract, merge};
use clap::{ValueEnum, ValueHint};
use sando::config;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, TableLike, Value};

use crate::status;

/// Every file under `templates/`, by its path there.
static FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));

/// The workspace the examples are in, which their manifests defer to.
const WORKSPACE: &str = "workspace.toml";

#[derive(Debug, clap::Args)]
pub struct Options {
    /// Where to write the site: a new directory, or an empty one.
    #[arg(value_name = "DIR", value_hint = ValueHint::DirPath)]
    path: Option<PathBuf>,
    /// What to start from.
    #[arg(long)]
    template: Option<Template>,
    /// How the site will be deployed.
    #[arg(long)]
    deploy: Option<Deploy>,
    /// Where an application that is a server keeps its state (default: memory).
    #[arg(long)]
    state: Option<State>,
    /// What it is drawn with (default: plain).
    #[arg(long)]
    look: Option<Look>,
    /// The cargo package's name (default: the directory's).
    #[arg(long)]
    name: Option<String>,
    /// A static site's languages, the one its templates are written in first
    /// (default: en-GB).
    #[arg(long, value_name = "CODES", value_delimiter = ',')]
    locales: Option<Vec<String>>,
    /// Do not make the directory a git repository.
    #[arg(long)]
    no_git: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Template {
    /// An application on askamastar, whose open pages keep themselves up to date.
    Askamastar,
    /// A server on axum and askama, with one page and nothing else.
    Minimal,
    /// A site written out as files, in one language or several, with Tailwind.
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Deploy {
    /// The server as one file, with its assets inside (askamastar, minimal).
    Binary,
    /// dist/, for any host of static files (static).
    Files,
    /// An image, of the server or of dist/ served by nano-web, and what runs it:
    /// kubernetes.yaml, and for the server compose.yaml.
    Container,
    /// Cloudflare Workers: the application in a Durable Object, the minimal site
    /// in a Worker alone, or the static site's files.
    Workers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum State {
    /// In the server's memory, for a site that is one process.
    Memory,
    /// In a Redis or a Valkey, for a site that is several.
    Redis,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Redis => "redis",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Look {
    /// A stylesheet of its own, to make what you like of.
    Plain,
    /// The kōan web kit's controls, colours and type (koan-kit-web).
    Koan,
}

impl Look {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Koan => "koan",
        }
    }
}

impl Template {
    /// The name on the command line, which is its directory in `templates/`.
    fn name(self) -> &'static str {
        match self {
            Self::Askamastar => "askamastar",
            Self::Minimal => "minimal",
            Self::Static => "static",
        }
    }

    /// The example it is, by its package's name.
    fn example(self) -> &'static str {
        match self {
            Self::Askamastar => "askamastar-example",
            Self::Minimal => "minimal-example",
            Self::Static => "static-example",
        }
    }

    /// How it can be deployed.
    fn deployments(self) -> &'static [Deploy] {
        match self {
            Self::Askamastar | Self::Minimal => {
                &[Deploy::Binary, Deploy::Container, Deploy::Workers]
            }
            Self::Static => &[Deploy::Files, Deploy::Container, Deploy::Workers],
        }
    }
}

impl Deploy {
    /// The name on the command line.
    fn name(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Files => "files",
            Self::Container => "container",
            Self::Workers => "workers",
        }
    }

    fn describe(self, template: Template) -> (&'static str, &'static str) {
        match (self, template) {
            (Self::Binary, _) => ("One binary", "the server, with its assets inside"),
            (Self::Files, _) => ("Files", "dist/, for any static host"),
            (Self::Container, Template::Askamastar | Template::Minimal) => (
                "Containers",
                "the server in an image, for Docker Compose or Kubernetes",
            ),
            (Self::Container, Template::Static) => (
                "A container",
                "dist/, served by nano-web, for Docker or Kubernetes",
            ),
            (Self::Workers, Template::Askamastar) => (
                "Cloudflare Workers",
                "in a Durable Object, which keeps its state",
            ),
            (Self::Workers, Template::Minimal) => {
                ("Cloudflare Workers", "in a Worker, which keeps nothing")
            }
            (Self::Workers, Template::Static) => ("Cloudflare Workers", "dist/, as static assets"),
        }
    }
}

/// What was chosen.
#[derive(Debug)]
struct Site {
    name: String,
    template: Template,
    deploy: Deploy,
    /// Where a server keeps its state. The other deployments leave no choice.
    state: Option<State>,
    look: Look,
    /// Empty for a template that has no languages.
    locales: Vec<String>,
}

pub fn run(options: Options) -> anyhow::Result<ExitCode> {
    let missing = options.path.is_none()
        || options.template.is_none()
        || options.deploy.is_none()
            && options
                .template
                .is_some_and(|template| template.deployments().len() > 1);
    let asking = missing && io::stdin().is_terminal() && io::stderr().is_terminal();
    let no_git = options.no_git;

    if asking {
        cliclack::intro("sdo new")?;
    }
    let (dir, site) = match choose(options, asking) {
        // A question left with Escape or Ctrl-C, which cliclack has said.
        Err(error) if asking && interrupted(&error) => return Ok(ExitCode::FAILURE),
        chosen => chosen?,
    };

    write(&site, &dir).with_context(|| format!("writing {}", dir.display()))?;
    if !no_git {
        init(&dir);
    }

    let mut next = vec!["mise install".to_owned(), "mise run dev".to_owned()];
    if dir != Path::new(".") {
        next.insert(0, format!("cd {}", quoted(&dir)));
    }
    if asking {
        cliclack::note("Next", next.join("\n"))?;
        cliclack::outro(format!(
            "{} is written. Its README.md says what is where.",
            site.name
        ))?;
    } else {
        status::say(
            "Created",
            format_args!("{} ({})", site.name, site.choices().join(", ")),
        );
        status::say("Next", next.join(" && "));
    }
    Ok(ExitCode::SUCCESS)
}

fn interrupted(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::Interrupted)
}

/// The directory an answer names, with the `~` that a shell would have expanded
/// in an argument.
fn typed(answer: &str) -> PathBuf {
    let answer = Path::new(answer.trim());
    match (answer.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => answer.to_owned(),
    }
}

/// `dir` as a shell reads it.
fn quoted(dir: &Path) -> String {
    let dir = dir.to_string_lossy();
    let plain = |c: char| c.is_alphanumeric() || "/._-+".contains(c);
    if dir.chars().all(plain) {
        dir.into_owned()
    } else {
        format!("'{}'", dir.replace('\'', r"'\''"))
    }
}

/// The site the flags describe, asking for what they leave out.
fn choose(options: Options, asking: bool) -> anyhow::Result<(PathBuf, Site)> {
    let given = options.name;
    let dir = match options.path {
        Some(dir) => dir,
        None if asking => {
            let named = given.is_some();
            let dir: String = cliclack::input("Where should the site go?")
                .placeholder("./site")
                .validate(move |dir: &String| {
                    let dir = typed(dir);
                    vacant(&dir)
                        .and_then(|()| {
                            if named {
                                Ok(())
                            } else {
                                named_by(&dir).map(drop)
                            }
                        })
                        .map_err(|error| format!("{error:#}"))
                })
                .interact()?;
            typed(&dir)
        }
        None => bail!("say where the site should go: sdo new DIR"),
    };
    vacant(&dir)?;
    let name = match given {
        Some(name) => name,
        None => named_by(&dir)?,
    };

    let template = match options.template {
        Some(template) => template,
        None if asking => cliclack::select("What are you making?")
            .item(
                Template::Askamastar,
                "An application",
                "on askamastar: a server whose open pages keep themselves up to date",
            )
            .item(
                Template::Minimal,
                "A small server",
                "on axum and askama: one page, and nothing else",
            )
            .item(
                Template::Static,
                "A static site",
                "askama templates written out as files, with Tailwind",
            )
            .interact()?,
        None => bail!("--template is needed: askamastar, minimal or static"),
    };
    package(&name, template)?;

    let deployments = template.deployments();
    let deploy = match options.deploy {
        Some(deploy) if deployments.contains(&deploy) => deploy,
        Some(deploy) => bail!(
            "--deploy {} is not for --template {}, which takes {}",
            deploy.name(),
            template.name(),
            names(deployments)
        ),
        None if deployments.len() == 1 => deployments[0],
        None if asking => {
            let mut question = cliclack::select("How will it be deployed?");
            for deploy in deployments {
                let (label, hint) = deploy.describe(template);
                question = question.item(*deploy, label, hint);
            }
            question.interact()?
        }
        None => bail!("--deploy is needed: {}", names(deployments)),
    };

    let server =
        template == Template::Askamastar && matches!(deploy, Deploy::Binary | Deploy::Container);
    let state = match options.state {
        Some(state) if server => Some(state),
        Some(_) => bail!("--state is for an askamastar site deployed as binary or container"),
        None if server && asking => {
            let state = cliclack::select("Where does it keep its state?")
                .item(
                    State::Memory,
                    "In memory",
                    "for one process; lost when it stops",
                )
                .item(State::Redis, "In Redis", "or Valkey, for several processes")
                .interact()?;
            Some(state)
        }
        None if server => Some(State::Memory),
        None => None,
    };

    let look = match options.look {
        Some(look) => look,
        None if asking => cliclack::select("What is it drawn with?")
            .item(
                Look::Plain,
                "Its own stylesheet",
                "to make what you like of",
            )
            .item(
                Look::Koan,
                "The kōan web kit",
                "koan-kit-web's controls, colours and type",
            )
            .interact()?,
        None => Look::Plain,
    };

    let locales = match (template, options.locales) {
        (Template::Askamastar | Template::Minimal, None) => Vec::new(),
        (Template::Askamastar | Template::Minimal, Some(_)) => {
            bail!("--locales is for --template static")
        }
        (Template::Static, Some(locales)) => locales,
        (Template::Static, None) if asking => {
            let locales: String =
                cliclack::input("Which languages? The one the templates are in comes first.")
                    .default_input("en-GB")
                    .validate(|locales: &String| languages(&split(locales)))
                    .interact()?;
            split(&locales)
        }
        (Template::Static, None) => vec!["en-GB".to_owned()],
    };
    if template == Template::Static {
        languages(&locales).map_err(|message| anyhow::anyhow!("--locales: {message}"))?;
    }

    let site = Site {
        name,
        template,
        deploy,
        state,
        look,
        locales,
    };
    Ok((dir, site))
}

fn names(deployments: &[Deploy]) -> String {
    let names: Vec<_> = deployments.iter().map(|deploy| deploy.name()).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn split(locales: &str) -> Vec<String> {
    locales
        .split([',', ' '])
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether a site can have these languages, less where in Sando.toml they
/// would be.
fn languages(locales: &[String]) -> Result<(), String> {
    config::check_locales(locales).map_err(|message| match message.split_once(": ") {
        Some((_, reason)) => reason.to_owned(),
        None => message,
    })?;
    // A catalogue says how its language counts, which is not known for all.
    for code in locales {
        Forms::new(code)
            .and_then(|forms| forms.expression(code).map(drop))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Whether a site can be written into `dir`: nothing is there yet, or a
/// repository with nothing in it.
fn vacant(dir: &Path) -> anyhow::Result<()> {
    ensure!(!dir.as_os_str().is_empty(), "name a directory");
    match std::fs::read_dir(dir) {
        Ok(mut entries) => {
            let taken = entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() != ".git"));
            ensure!(!taken, "{} is not empty", dir.display());
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("reading {}", dir.display())),
    }
}

/// The package's name when only the directory is given.
fn named_by(dir: &Path) -> anyhow::Result<String> {
    let path = std::path::absolute(dir).context("reading the current directory")?;
    let name = path.file_name().and_then(|name| name.to_str());
    let name =
        name.with_context(|| format!("name the package of {} with --name", dir.display()))?;
    spelled(name).with_context(|| format!("naming the package {name:?}; --name takes another"))?;
    Ok(name.to_owned())
}

/// Cargo's rule for a package's name, less the capitals that an image, a Worker
/// and a library cannot have in theirs.
fn spelled(name: &str) -> anyhow::Result<()> {
    ensure!(
        name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.ends_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name
                .chars()
                .all(|c| { c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' }),
        "a site's name is lower-case letters, digits, - and _, from a letter to a letter or digit"
    );
    Ok(())
}

/// Names that a package made of a library and a binary cannot have: Rust's
/// keywords, its own crates, and the directories cargo keeps beside a binary.
const RESERVED: &str = "abstract alloc as async await become box break build const continue core \
    crate deps do dyn else enum examples extern false final fn for gen if impl in incremental let \
    loop macro match mod move mut override priv proc_macro pub ref return self static std struct \
    super test trait true try type typeof union unsafe unsized use virtual where while yield";

/// Refuses a name that cannot be the package's in this template: one that
/// cargo refuses, or that something in the site has already.
fn package(name: &str, template: Template) -> anyhow::Result<()> {
    spelled(name)?;
    let library = name.replace('-', "_");
    ensure!(
        !RESERVED.split_whitespace().any(|word| word == library),
        "{name:?} is a name Rust or cargo keeps for itself; --name takes another"
    );
    // Whatever the deployment, so that a name does not decide what it can be.
    let mut depended = false;
    for (path, _) in FILES {
        if path.starts_with(template.name()) && path.ends_with("/manifest.toml") {
            let mut manifest: DocumentMut = text(path)?.parse()?;
            depended |= dependencies(manifest.as_table_mut()).iter().any(|table| {
                let mut names = table.iter().map(|(name, _)| name.replace('-', "_"));
                names.any(|name| name == library)
            });
        }
    }
    let run = FILES.iter().any(|(path, _)| {
        let binary = path.strip_prefix(template.name());
        binary.and_then(|path| path.strip_prefix("/src/bin/")) == Some(&format!("{library}.rs"))
    });
    ensure!(
        !depended && !run,
        "the site already has something named {name:?}; --name takes another"
    );
    Ok(())
}

/// A template's text, by its path in `templates/`.
fn text(path: &str) -> anyhow::Result<&'static str> {
    let found = FILES.iter().find(|(name, _)| *name == path);
    let (_, bytes) = found.with_context(|| format!("no template {path}"))?;
    std::str::from_utf8(bytes).with_context(|| format!("{path} is not text"))
}

impl Site {
    /// What was chosen, by the names on the command line.
    fn choices(&self) -> Vec<&'static str> {
        [self.template.name(), self.deploy.name()]
            .into_iter()
            .chain(self.state.map(State::name))
            .chain([self.look.name()])
            .collect()
    }

    /// The template's own layers for what else was chosen, by their directories
    /// in `templates/`, where there are any.
    fn own(&self) -> Vec<String> {
        let (template, others) = (self.template.name(), &self.choices()[1..]);
        others
            .iter()
            .map(|choice| format!("{template}-{choice}"))
            .collect()
    }

    /// Every file of the site, by its path in it.
    fn files(&self) -> anyhow::Result<BTreeMap<String, Vec<u8>>> {
        let mut files = BTreeMap::<String, Vec<u8>>::new();
        let layers = ["site".to_owned(), self.template.name().to_owned()];
        for layer in layers.into_iter().chain(self.own()) {
            for (path, bytes) in FILES {
                let Some(path) = path
                    .strip_prefix(&layer)
                    .and_then(|path| path.strip_prefix('/'))
                else {
                    continue;
                };
                // The catalogues of languages it does not have.
                if let Some((code, _)) = path
                    .strip_prefix("locales/")
                    .and_then(|path| path.split_once('/'))
                    && !self.locales.iter().any(|locale| locale == code)
                {
                    continue;
                }
                // Under other names in `templates/`, where cargo and git would
                // take them for their own.
                let named = |path| match path {
                    "manifest.toml" => "Cargo.toml",
                    "gitignore" => ".gitignore",
                    path => path,
                };
                if let Some(path) = path.strip_prefix("merge/") {
                    let whole = files.get_mut(named(path));
                    let whole = whole.with_context(|| format!("no {path} to merge into"))?;
                    *whole = std::str::from_utf8(whole)
                        .map_err(anyhow::Error::from)
                        .and_then(|text| merged(text, std::str::from_utf8(bytes)?))
                        .with_context(|| format!("merging into {path}"))?
                        .into_bytes();
                    continue;
                }
                let contents = match std::str::from_utf8(bytes) {
                    Ok(text) => {
                        let filled = self
                            .fill(path, text)
                            .with_context(|| format!("the template's {path}"))?;
                        // Every part of it was for other sites.
                        if filled.is_empty() && !text.is_empty() {
                            continue;
                        }
                        filled.into_bytes()
                    }
                    Err(_) => bytes.to_vec(),
                };
                files.insert(named(path).to_owned(), contents);
            }
        }
        Ok(files)
    }

    /// A template's text as this site has it.
    fn fill(&self, path: &str, text: &str) -> anyhow::Result<String> {
        let (choices, own) = (self.choices(), self.own());
        let own = own.iter().map(String::as_str);
        let mut text = parts(text, &choices.into_iter().chain(own).collect::<Vec<_>>());
        match path {
            "manifest.toml" => text = manifest(&text, crate::new::text(WORKSPACE)?)?,
            "Sando.toml" if !self.locales.is_empty() => {
                let mut config: DocumentMut = text.parse()?;
                config["i18n"]["source"] = self.locales[0].as_str().into();
                config["i18n"]["locales"] = self
                    .locales
                    .iter()
                    .map(String::as_str)
                    .collect::<Array>()
                    .into();
                text = config.to_string();
            }
            "mise.toml" => {
                text = text
                    .replace("SANDO_VERSION", env!("CARGO_PKG_VERSION"))
                    .replace("SITE_NAME", &self.name);
            }
            // Its objects have names as hosts do, without an underscore.
            "kubernetes.yaml" => {
                let name = self.name.replace('_', "-");
                return Ok(renamed(&text, self.template.example(), &name));
            }
            _ => {}
        }
        Ok(renamed(&text, self.template.example(), &self.name))
    }
}

/// `text` with one package's name for another's, and its library's.
fn renamed(text: &str, from: &str, to: &str) -> String {
    let library = |name: &str| name.replace('-', "_");
    let (from_library, to_library) = (library(from), library(to));
    // Each apart, or the second would find itself in what the first put there.
    let pieces = text
        .split(from)
        .map(|text| text.replace(&from_library, &to_library));
    pieces.collect::<Vec<_>>().join(to)
}

/// `text` with only the marked parts whose names were chosen, and no marks.
fn parts(text: &str, chosen: &[&str]) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut keep = true;
    for line in text.split_inclusive('\n') {
        match line.split_once("sdo-new:") {
            Some((_, names)) => {
                keep = names
                    .split_whitespace()
                    .any(|name| name == "end" || chosen.contains(&name));
            }
            None if keep => kept.push_str(line),
            None => {}
        }
    }
    kept
}

/// A TOML file with what another adds to it.
fn merged(whole: &str, more: &str) -> anyhow::Result<String> {
    let mut whole: DocumentMut = whole.parse()?;
    let more: DocumentMut = more.parse()?;
    merge(whole.as_table_mut(), more.as_table());
    Ok(whole.to_string())
}

/// Tables take in keys and arrays values. A list of tables goes before the one
/// there is, since a step runs before those after it.
fn merge(whole: &mut dyn TableLike, more: &dyn TableLike) {
    for (key, item) in more.iter() {
        match (whole.get_mut(key), item) {
            (Some(Item::ArrayOfTables(there)), Item::ArrayOfTables(more)) => {
                let mut all = ArrayOfTables::new();
                for table in more {
                    let mut table = table.clone();
                    // Written where it now is, not where it was in its own file.
                    table.set_position(None);
                    all.push(table);
                }
                all.extend(there.iter().cloned());
                *there = all;
            }
            (Some(there), item) if there.is_array() && item.is_array() => {
                if let (Some(there), Some(more)) = (there.as_array_mut(), item.as_array()) {
                    let spaced = |value: &Value| value.clone().decorated(" ", "");
                    there.extend(more.iter().map(spaced));
                }
            }
            (Some(there), item) if there.is_table_like() && item.is_table_like() => {
                if let (Some(there), Some(more)) = (there.as_table_like_mut(), item.as_table_like())
                {
                    merge(there, more);
                }
            }
            _ => {
                let mut item = item.clone();
                if let Item::ArrayOfTables(tables) = &mut item {
                    for table in tables.iter_mut() {
                        table.set_position(None);
                    }
                }
                whole.insert(key, item);
            }
        }
    }
}

/// Every table of dependencies in a manifest, the workspace's and those for some
/// targets included.
pub fn dependencies(manifest: &mut dyn TableLike) -> Vec<&mut dyn TableLike> {
    let mut found = Vec::new();
    for (name, item) in manifest.iter_mut() {
        let Some(table) = item.as_table_like_mut() else {
            continue;
        };
        match name.get() {
            "dependencies" | "dev-dependencies" | "build-dependencies" => found.push(table),
            "workspace" => found.extend(dependencies(table)),
            "target" => {
                for (_, target) in table.iter_mut() {
                    found.extend(
                        target
                            .as_table_like_mut()
                            .map(dependencies)
                            .unwrap_or_default(),
                    );
                }
            }
            _ => {}
        }
    }
    found
}

/// An example's manifest as a package of its own: what it takes from the
/// workspace is written out, and what is the example's alone is left out.
fn manifest(example: &str, workspace: &str) -> anyhow::Result<String> {
    let mut manifest: DocumentMut = example.parse()?;
    let workspace: DocumentMut = workspace.parse()?;
    let shared = workspace.get("workspace").context("[workspace]")?;

    let package = manifest["package"].as_table_mut().context("[package]")?;
    for key in ["description", "license"] {
        package.remove(key);
    }
    package.insert("version", "0.1.0".into());
    let edition = shared["package"]["edition"].as_str().context("edition")?;
    package.insert("edition", edition.into());

    for table in dependencies(manifest.as_table_mut()) {
        let names: Vec<_> = table.iter().map(|(name, _)| name.to_owned()).collect();
        for name in names {
            let own = table.get(&name).context("a dependency")?;
            if own.get("workspace").is_none() {
                continue;
            }
            let whole = shared["dependencies"]
                .get(&name)
                .with_context(|| format!("{name} in the workspace"))?;
            let dependency = resolved(own, whole).with_context(|| name.clone())?;
            // `name.workspace = true` keeps the comment above it on `workspace`.
            let above = own
                .as_table_like()
                .filter(|own| own.is_dotted())
                .and_then(|own| own.key("workspace")?.leaf_decor().prefix().cloned());
            table.insert(&name, Item::Value(dependency));
            if let (Some(above), Some(mut key)) = (above, table.key_mut(&name)) {
                key.leaf_decor_mut().set_prefix(above);
            }
        }
    }

    manifest.remove("lints");
    let mut text = manifest.to_string();
    for (tool, lints) in shared["lints"].as_table_like().context("lints")?.iter() {
        let lints = lints.as_table().context("a table of lints")?;
        text.push_str(&format!("\n[lints.{tool}]\n{lints}"));
    }
    Ok(text)
}

/// A dependency with what the workspace says of it, and not where it is on
/// this disk.
fn resolved(own: &Item, workspace: &Item) -> anyhow::Result<Value> {
    if let Some(version) = workspace.as_str()
        && own.get("features").is_none()
    {
        return Ok(version.into());
    }
    let mut whole = InlineTable::new();
    let version = workspace
        .as_str()
        .or_else(|| workspace.get("version")?.as_str());
    whole.insert("version", version.context("no version")?.into());
    if let Some(default) = workspace.get("default-features").and_then(Item::as_bool) {
        whole.insert("default-features", default.into());
    }
    let features: Array = [workspace, own]
        .into_iter()
        .filter_map(|item| item.get("features")?.as_array())
        .flat_map(|features| features.iter().filter_map(Value::as_str))
        .collect();
    if !features.is_empty() {
        whole.insert("features", features.into());
    }
    if whole.len() == 1 {
        return Ok(version.context("no version")?.into());
    }
    Ok(whole.into())
}

fn write(site: &Site, dir: &Path) -> anyhow::Result<()> {
    let files = site.files()?;
    for (path, contents) in &files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
        std::fs::write(&path, contents).with_context(|| path.display().to_string())?;
    }
    catalogues(site, dir, &files)
}

/// Every language gets a catalogue with the templates' messages in it, ready
/// to translate; those the example has are translated already.
fn catalogues(site: &Site, dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> anyhow::Result<()> {
    let mut messages = Vec::new();
    for (path, contents) in files.range("templates/".to_owned()..) {
        if site.locales.is_empty() || !path.starts_with("templates/") {
            break;
        }
        let template = std::str::from_utf8(contents)?;
        messages.extend(extract::from_str(template, path, &Syntax::default())?);
    }
    for code in &site.locales {
        let path = dir.join("locales").join(code).join("messages.po");
        merge::create_catalog(&path, code)?;
        merge::into_catalog(&path, code, &messages)?;
    }
    Ok(())
}

/// Makes `dir` a repository, unless it is in one or there is no git.
fn init(dir: &Path) {
    let git = |args: &[&str]| {
        let mut git = Command::new("git");
        git.args(args).current_dir(dir);
        git.stdout(Stdio::null()).stderr(Stdio::null()).status()
    };
    let inside = git(&["rev-parse", "--is-inside-work-tree"]);
    if inside.is_ok_and(|status| !status.success())
        && !git(&["init"]).is_ok_and(|status| status.success())
    {
        status::warn("git init failed, so the site is not a repository");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_site(name: &str) -> impl Iterator<Item = Site> {
        [Template::Askamastar, Template::Minimal, Template::Static]
            .into_iter()
            .flat_map(|template| template.deployments().iter().map(move |to| (template, *to)))
            .flat_map(|(template, deploy)| {
                let states: &[_] = match (template, deploy) {
                    (Template::Askamastar, Deploy::Binary | Deploy::Container) => {
                        &[Some(State::Memory), Some(State::Redis)]
                    }
                    _ => &[None],
                };
                states.iter().map(move |state| (template, deploy, *state))
            })
            .flat_map(|site| [Look::Plain, Look::Koan].map(move |look| (site, look)))
            .map(move |((template, deploy, state), look)| Site {
                name: name.to_owned(),
                template,
                deploy,
                state,
                look,
                locales: match template {
                    Template::Askamastar | Template::Minimal => Vec::new(),
                    Template::Static => vec!["en-GB".to_owned(), "fr-FR".to_owned()],
                },
            })
    }

    #[test]
    fn a_site_has_nothing_of_the_example_it_came_from() {
        for site in every_site("corner-shop") {
            let files = site.files().expect("the site is written");
            for name in [
                "Cargo.toml",
                "Sando.toml",
                ".gitignore",
                "mise.toml",
                "README.md",
            ] {
                assert!(files.contains_key(name), "{site:?} has {name}");
            }
            for (path, contents) in &files {
                let text = String::from_utf8_lossy(contents);
                for left in [
                    site.template.example(),
                    &site.template.example().replace('-', "_"),
                    "sdo-new:",
                    "SANDO_VERSION",
                    "SITE_NAME",
                    "workspace",
                ] {
                    assert!(!text.contains(left), "{site:?}: {path} has {left}");
                }
            }
        }
    }

    #[test]
    fn a_deployment_brings_its_own_files_and_parts() {
        for site in every_site("site") {
            let files = site.files().expect("the site is written");
            let has = |path: &str, text: &str| {
                files
                    .get(path)
                    .is_some_and(|file| String::from_utf8_lossy(file).contains(text))
            };
            let workers = site.deploy == Deploy::Workers;
            assert_eq!(has("wrangler.toml", "name = \"site\""), workers);
            assert_eq!(has("mise.toml", "[tasks.deploy]"), workers);
            let is_static = site.template == Template::Static;
            let askamastar = site.template == Template::Askamastar;
            let container = site.deploy == Deploy::Container;
            assert_eq!(has("Dockerfile", "nano-web"), container && is_static);
            assert_eq!(
                has("Dockerfile", "COPY site /server"),
                container && !is_static
            );
            assert_eq!(has("mise.toml", "[tasks.image]"), container);
            assert_eq!(has("mise.toml", "--tag ${IMAGE:-site} dist"), container);
            assert_eq!(has("Cargo.toml", "askamastar = "), askamastar || is_static);
            let redis = site.state == Some(State::Redis);
            assert_eq!(
                has("compose.yaml", "image: ${IMAGE:-site}"),
                container && !is_static
            );
            assert_eq!(has("compose.yaml", "valkey"), container && redis);
            assert_eq!(
                has("kubernetes.yaml", "image: ghcr.io/you/site:1"),
                container
            );
            assert_eq!(
                has("kubernetes.yaml", "redis://site-valkey/"),
                container && redis
            );
            let koan = site.look == Look::Koan;
            assert_eq!(has("mise.toml", "tailwindcss"), is_static || koan);
            assert_eq!(has("mise.toml", "[tasks.kit]"), koan);
            assert_eq!(has("mise.toml", "node = "), workers || koan);
            assert_eq!(has("Cargo.toml", "koan-kit-web = "), koan);
            assert_eq!(has("styles/app.css", "./kit/theme.css"), koan);
            assert_eq!(files.contains_key("assets/style.css"), !is_static && !koan);
            let config: DocumentMut = String::from_utf8_lossy(&files["Sando.toml"])
                .parse()
                .expect("it parses");
            assert_eq!(config.contains_key("routes"), askamastar || is_static);
            let steps = config.get("steps").and_then(Item::as_array_of_tables);
            let steps: Vec<_> = steps
                .into_iter()
                .flatten()
                .filter_map(|step| step["name"].as_str())
                .collect();
            let expected = [
                ("kit", koan),
                ("tailwind", koan || is_static),
                ("messages", is_static),
                ("valkey", redis),
            ];
            let expected: Vec<_> = expected
                .into_iter()
                .filter_map(|(step, has)| has.then_some(step))
                .collect();
            assert_eq!(steps, expected, "{site:?}");
            assert_eq!(has("Sando.toml", "headers = true"), is_static && !container);
            assert_eq!(has("Sando.toml", "as = \"binary\""), !workers && !is_static);
            assert_eq!(has("Sando.toml", "as = \"worker\""), workers && !is_static);
            assert_eq!(has("src/worker.rs", "Site"), workers && askamastar);
            assert_eq!(
                has("src/lib.rs", "worker::event"),
                workers && !is_static && !askamastar
            );
            assert_eq!(has("src/items.rs", "Topics::redis"), redis);
            assert_eq!(has("Cargo.toml", "\nredis = "), redis);
        }
    }

    #[test]
    fn a_manifest_takes_in_what_the_workspace_said() {
        let example = r#"
[package]
name = "example"
description = "An example"
version.workspace = true
edition.workspace = true
license.workspace = true
publish = false

[dependencies]
anyhow.workspace = true
own = "2"
sando = { workspace = true, features = ["assets"] }
# Read by the forms.
serde.workspace = true

[target.'cfg(unix)'.dependencies]
anyhow.workspace = true

[lints]
workspace = true
"#;
        let workspace = r#"
[workspace]
members = []

[workspace.package]
version = "9.9.9"
edition = "2024"
license = "MIT"

[workspace.dependencies]
# Moves with the version.
sando = { path = "crates/sando", version = "0.5.1", default-features = false }
anyhow = "1"
serde = { version = "1.0", features = ["derive"] }

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }

[profile.release]
strip = true
"#;
        assert_eq!(
            manifest(example, workspace).expect("both parse"),
            r#"
[package]
name = "example"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
anyhow = "1"
own = "2"
sando = { version = "0.5.1", default-features = false, features = ["assets"] }
# Read by the forms.
serde = { version = "1.0", features = ["derive"] }

[target.'cfg(unix)'.dependencies]
anyhow = "1"

[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
all = { level = "deny", priority = -1 }
"#
        );
    }

    #[test]
    fn what_is_merged_is_written_where_it_belongs() {
        let whole = "\
[assets]
dir = \"assets\"
fixed = [\"robots.txt\"]

[[steps]]
name = \"tailwind\"

[build]
as = \"binary\"
";
        let more = "\
[assets]
fixed = [\"font.woff2\"]

# Comes first.
[[steps]]
name = \"kit\"
";
        assert_eq!(
            merged(whole, more).expect("both parse"),
            "\
[assets]
dir = \"assets\"
fixed = [\"robots.txt\", \"font.woff2\"]

# Comes first.
[[steps]]
name = \"kit\"

[[steps]]
name = \"tailwind\"

[build]
as = \"binary\"
"
        );
    }

    #[test]
    fn a_name_the_site_could_not_have_is_refused() {
        for name in [
            "",
            "2go",
            "my.site",
            "my site",
            "Shop",
            "shop-",
            "static",
            "test",
            "askamastar",
        ] {
            assert!(package(name, Template::Static).is_err(), "{name:?}");
        }
        // What only one deployment depends on.
        assert!(package("worker", Template::Askamastar).is_err());
        // The extractor is a binary of the static site's.
        assert!(package("messages", Template::Static).is_err());
        for name in ["site", "corner-shop", "shop_2"] {
            package(name, Template::Static).expect(name);
        }
    }

    #[test]
    fn kubernetes_takes_the_names_of_a_sites_objects() {
        for site in every_site("my_site") {
            let files = site.files().expect("the site is written");
            assert_eq!(
                files.contains_key("kubernetes.yaml"),
                site.deploy == Deploy::Container
            );
            if let Some(objects) = files.get("kubernetes.yaml") {
                let objects = String::from_utf8_lossy(objects);
                assert!(objects.contains("  name: my-site\n"), "{site:?}");
                assert!(!objects.contains("my_site"), "{site:?}");
            }
        }
    }

    #[test]
    fn a_name_that_holds_the_examples_is_written_once() {
        let text = "name = \"static-example\"\nuse static_example::router;\n";
        assert_eq!(
            renamed(text, "static-example", "my_static_example"),
            "name = \"my_static_example\"\nuse my_static_example::router;\n"
        );
        assert_eq!(
            renamed(text, "static-example", "my-static-example"),
            "name = \"my-static-example\"\nuse my_static_example::router;\n"
        );
    }

    #[test]
    fn a_typed_directory_can_be_in_the_home_directory() {
        let home = std::env::home_dir().expect("a home directory");
        assert_eq!(typed(" ~/code/shop "), home.join("code/shop"));
        assert_eq!(typed("./~shop"), Path::new("./~shop"));
    }

    #[test]
    fn a_language_that_no_catalogue_can_count_in_is_refused() {
        let codes = |codes: &[&str]| {
            codes
                .iter()
                .map(|code| (*code).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(languages(&codes(&["en-GB", "ar-EG"])).is_ok());
        let refused = languages(&codes(&["en-GB", "is-IS"])).expect_err("no plural rule");
        assert!(refused.contains("is-IS"), "{refused}");
    }

    #[test]
    fn marked_parts_are_kept_by_name() {
        let text = "a\n# sdo-new: files workers\nb\n# sdo-new: end\n<!-- sdo-new: container -->\nc\n<!-- sdo-new: end -->\nd\n";
        assert_eq!(parts(text, &["static", "files"]), "a\nb\nd\n");
        assert_eq!(parts(text, &["static", "container"]), "a\nc\nd\n");
    }

    #[test]
    fn a_directory_is_named_as_a_shell_reads_it() {
        assert_eq!(quoted(Path::new("../site")), "../site");
        assert_eq!(quoted(Path::new("Bob's site")), r"'Bob'\''s site'");
    }
}
