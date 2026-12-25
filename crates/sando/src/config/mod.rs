//! `Sando.toml`: finding it, reading it strictly, and resolving what it says.
//!
//! `sdo` and an app's build script both start here, so the toolchain and the
//! app cannot disagree about the site. Everything is checked at load:
//! unknown keys (by path), placeholders, locale codes, catalogues on disk and
//! locale names, so a mistake stops `sdo check` and `cargo build` alike with
//! the key that caused it.

mod i18n;
mod pattern;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{Direction, Fuzzy};

pub use i18n::ResolvedLocale;
pub use pattern::substitute;

/// The name documentation uses, capitalised like `Cargo.toml`.
pub const FILE: &str = "Sando.toml";
/// Also accepted, as rustfmt accepts `.rustfmt.toml`. A directory with both
/// is an error rather than a precedence rule nobody remembers.
pub const FILE_LOWER: &str = "sando.toml";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No configuration above the starting directory. Create `Sando.toml` at
    /// the site's root, or run from inside the site.
    #[error("no {FILE} in {} or any directory above it", start.display())]
    NotFound { start: PathBuf },
    /// Two configurations in one directory. Delete one of them.
    #[error("{} has both {FILE} and {FILE_LOWER}; keep one", dir.display())]
    Ambiguous { dir: PathBuf },
    /// The file or a directory it names could not be read.
    #[error("reading {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A file generated from the configuration could not be written.
    #[error("writing {}: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The configuration says something wrong; the message names the key.
    /// Fix the file: reading it again changes nothing.
    #[error("{}: {message}", path.display())]
    Invalid { path: PathBuf, message: String },
}

/// `Sando.toml` as written. [`Project`] holds it with everything resolved.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub site: Site,
    pub app: App,
    pub routes: Option<Routes>,
    pub assets: Option<Assets>,
    pub i18n: Option<I18n>,
    #[serde(default)]
    pub build: Build,
    #[serde(default)]
    pub prerender: Prerender,
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub dev: Dev,
    #[serde(default)]
    pub serve: Serve,
    /// Tables the app owns, passed through unread. The app reads its own
    /// strictly with [`Project::ext`].
    #[serde(default)]
    pub ext: BTreeMap<String, toml::Table>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// Where the site is served, for URLs that leave it (canonical links,
    /// Open Graph images): `https://example.com`, with no trailing slash.
    pub origin: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// The cargo package to build and run.
    pub package: Option<String>,
    /// The binary within `package`, when it has more than one.
    pub bin: Option<String>,
    /// The arguments `package`'s binary is run with.
    #[serde(default)]
    pub args: Vec<String>,
    /// A shell command that runs the server, for a server not built by cargo.
    pub command: Option<String>,
    /// A shell command that builds what `command` runs.
    pub build: Option<String>,
    /// A path that answers 200 once the app can take traffic.
    #[serde(default = "root_path")]
    pub ready: String,
}

fn root_path() -> String {
    "/".to_owned()
}

/// An askamastar application's routes, each in a file that is named for its
/// address. `sdo` writes the module that has them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routes {
    /// The directory of the files, relative to `Sando.toml`. The module is
    /// beside it, with its name: `src/routes.rs`.
    #[serde(default = "src_routes")]
    pub dir: String,
}

fn src_routes() -> String {
    "src/routes".to_owned()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assets {
    /// The directory of source assets, relative to `Sando.toml`.
    pub dir: String,
    /// Assets published under their own names rather than a hashed one,
    /// because something outside the site asks for them by name.
    #[serde(default)]
    pub fixed: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct I18n {
    /// The locale the templates are written in.
    pub source: String,
    #[serde(default)]
    pub prefix: Prefix,
    /// Where each locale's catalogue is, with `{locale}` for its code:
    /// `locales/{locale}/messages.po`.
    pub catalogues: Option<String>,
    #[serde(default)]
    pub fuzzy: Fuzzy,
    pub locales: Vec<String>,
    /// Names for a locale CLDR's compiled data does not have.
    #[serde(default)]
    pub overrides: BTreeMap<String, Override>,
}

/// Which locales carry their code in their URLs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Prefix {
    /// The source locale at `/`, the others at `/{locale}/`, as Astro's
    /// `prefixDefaultLocale = false`.
    #[default]
    ExceptSource,
    /// Every locale at `/{locale}/`.
    All,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override {
    pub name: Option<String>,
    pub place: Option<String>,
    pub direction: Option<Direction>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// What `sdo build` makes of the site, unless `--as` says otherwise.
    #[serde(default, rename = "as")]
    pub kind: BuildAs,
}

/// What a site is deployed as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildAs {
    /// Every page and asset as a file, for a static host.
    #[default]
    Pages,
    /// The app as one file, with its assets inside.
    Binary,
    /// The app as a Cloudflare Worker, and its assets for Cloudflare to serve.
    Worker,
}

impl BuildAs {
    /// Why an app that is run by `launch` cannot be built as this, if it
    /// cannot: what carries its own assets is compiled by cargo.
    pub fn check(self, launch: &Launch) -> Result<(), String> {
        let what = match (self, launch) {
            (Self::Pages, _) | (_, Launch::Cargo { .. }) => return Ok(()),
            (Self::Binary, _) => "binary",
            (Self::Worker, _) => "worker",
        };
        Err(format!(
            "build.as: \"{what}\" is for an app that cargo builds, which `app.package` names"
        ))
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prerender {
    /// Whether a binary or a Worker comes with the pages that are the same for
    /// everyone until the next build, which the app says of each. The rest is
    /// left to the app. As `pages`, every page is written whatever this says.
    #[serde(default)]
    pub enabled: bool,
    /// Paths the crawl starts from besides `/`, with `{locale}` expanded over
    /// `[i18n].locales`.
    #[serde(default)]
    pub entries: Vec<String>,
    /// Paths the crawl does not follow, as prefixes: `/stub/` leaves every
    /// path under it alone. For links a static copy cannot answer, such as a
    /// demo's endpoints that only the running app serves.
    #[serde(default)]
    pub skip: Vec<String>,
    /// A path the app answers with its page for an address it does not have,
    /// and status 404. The page is written as `404.html` in that path's
    /// directory, where static hosts look for it. `{locale}` is expanded as
    /// in `entries`.
    pub not_found: Option<String>,
    /// Whether to write `_headers`, which has a static host answer with the
    /// headers the app answered with. Cloudflare and Netlify read it.
    #[serde(default)]
    pub headers: bool,
}

/// An external tool the asset pipeline runs. `{assets}` in a command is the
/// staging directory sandō hashes from.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    /// Run once, by `sdo build` and `sdo serve`.
    pub build: Option<String>,
    /// Run for the whole of `sdo dev`, watching on its own.
    pub watch: Option<String>,
    /// Run by `sdo dev` when a file matching `on` changes.
    pub dev: Option<String>,
    /// The files the step reads, as globs from `Sando.toml`'s directory.
    /// `sdo dev` runs `dev` when one changes, and does not restart the app
    /// for one that cargo does not compile: Tailwind's input stylesheet is
    /// the step's, not the app's.
    #[serde(default)]
    pub on: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dev {
    /// Where `sdo dev` listens.
    pub addr: Option<SocketAddr>,
    /// Files and directories outside the site that the app reads as it
    /// runs, relative to `Sando.toml`: documentation kept elsewhere in a
    /// repository, say. `sdo dev` watches them and restarts the app when one
    /// changes, as for a file beside `Sando.toml`.
    #[serde(default)]
    pub watch: Vec<String>,
    /// Whether a new instance of the app may run beside the one it replaces.
    /// An app that holds what only one can, such as a second port or a lock
    /// on its data, sets this to false: the old one is stopped first, and
    /// requests wait for the new one.
    #[serde(default = "yes")]
    pub overlap: bool,
}

impl Default for Dev {
    fn default() -> Self {
        Self {
            addr: None,
            watch: Vec::new(),
            overlap: true,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Serve {
    /// Where `sdo serve` listens.
    pub addr: Option<SocketAddr>,
}

/// How the app is built and started, from `[app]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Cargo {
        package: String,
        bin: Option<String>,
        args: Vec<String>,
    },
    Command {
        command: String,
        build: Option<String>,
    },
}

/// A site: its configuration, where it lives, and what resolving it gave.
#[derive(Debug)]
pub struct Project {
    /// The directory holding the configuration, which its paths are relative to.
    pub root: PathBuf,
    /// The configuration file itself.
    pub file: PathBuf,
    pub config: Config,
    pub launch: Launch,
    /// `[i18n].locales` in the order listed, empty without `[i18n]`.
    pub locales: Vec<ResolvedLocale>,
    /// `[prerender].entries` with `{locale}` expanded.
    pub entries: Vec<String>,
    /// `[prerender].not_found` with `{locale}` expanded, empty without it.
    pub not_found: Vec<String>,
}

impl Project {
    /// Finds the configuration in `start` or the nearest directory above it,
    /// and loads it.
    pub fn discover(start: &Path) -> Result<Self, Error> {
        Self::load(&find(start)?)
    }

    /// Reads, checks and resolves the configuration at `file`.
    pub fn load(file: &Path) -> Result<Self, Error> {
        let text = std::fs::read_to_string(file).map_err(|source| Error::Read {
            path: file.to_owned(),
            source,
        })?;
        let root = file
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_owned);
        let invalid = |message: String| Error::Invalid {
            path: file.to_owned(),
            message,
        };
        let config = parse(&text).map_err(invalid)?;
        let launch = check(&config, &root).map_err(invalid)?;
        let locales = match &config.i18n {
            Some(i18n) => i18n::resolve(i18n, &root, file)?,
            None => Vec::new(),
        };
        let entries = pattern::entries(&config, &locales).map_err(invalid)?;
        let not_found = pattern::not_found(&config, &locales).map_err(invalid)?;
        Ok(Self {
            root,
            file: file.to_owned(),
            config,
            launch,
            locales,
            entries,
            not_found,
        })
    }

    /// The files and directories whose change means resolving again, besides
    /// the configuration itself.
    pub fn watched(&self) -> Vec<PathBuf> {
        match self.config.i18n.as_ref() {
            Some(I18n {
                catalogues: Some(pattern),
                locales,
                ..
            }) => i18n::watched(pattern, locales, &self.root),
            _ => Vec::new(),
        }
    }

    /// The app's own `[ext.<name>]` table, read into `T`. `T` decides how
    /// strict to be; `#[serde(deny_unknown_fields)]` makes a typo an error.
    pub fn ext<T: DeserializeOwned>(&self, name: &str) -> Result<T, Error> {
        let invalid = |message: String| Error::Invalid {
            path: self.file.clone(),
            message,
        };
        let table = self
            .config
            .ext
            .get(name)
            .ok_or_else(|| invalid(format!("no [ext.{name}] table")))?;
        serde_path_to_error::deserialize(toml::Value::Table(table.clone())).map_err(|e| {
            let path = e.path().to_string();
            let at = if path == "." {
                format!("ext.{name}")
            } else {
                format!("ext.{name}.{path}")
            };
            invalid(format!("{at}: {}", e.inner().message()))
        })
    }
}

/// Whether `[i18n].locales` could list these, the first of them its source.
pub fn check_locales(locales: &[String]) -> Result<(), String> {
    let i18n = I18n {
        source: locales.first().cloned().unwrap_or_default(),
        prefix: Prefix::default(),
        catalogues: None,
        fuzzy: Fuzzy::default(),
        locales: locales.to_vec(),
        overrides: BTreeMap::new(),
    };
    match i18n::resolve(&i18n, Path::new(""), Path::new(FILE)) {
        Err(Error::Invalid { message, .. }) => Err(message),
        result => result.map(drop).map_err(|error| error.to_string()),
    }
}

/// The configuration in `start` or the nearest directory above it.
///
/// Names are compared exactly from a directory listing, since on a
/// case-insensitive file system asking for `Sando.toml` also finds
/// `sando.toml`, which would hide a directory that has both. A symbolic link
/// to a file counts as the file.
pub fn find(start: &Path) -> Result<PathBuf, Error> {
    for dir in start.ancestors() {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(source) if dir == start => {
                return Err(Error::Read {
                    path: dir.to_owned(),
                    source,
                });
            }
            Err(_) => continue,
        };
        let names: BTreeSet<_> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n == FILE || n == FILE_LOWER)
            .collect();
        match names.len() {
            0 => continue,
            1 => return Ok(dir.join(names.first().expect("one name"))),
            _ => {
                return Err(Error::Ambiguous {
                    dir: dir.to_owned(),
                });
            }
        }
    }
    Err(Error::NotFound {
        start: start.to_owned(),
    })
}

/// Parses the text strictly, naming the path of the key a failure is at.
fn parse(text: &str) -> Result<Config, String> {
    let de = toml::Deserializer::parse(text).map_err(|e| e.to_string())?;
    serde_path_to_error::deserialize(de).map_err(|e| {
        let path = e.path().to_string();
        let message = e.inner().message().to_owned();
        let line = e
            .inner()
            .span()
            .map(|span| text[..span.start].matches('\n').count() + 1);
        let at = match line {
            Some(line) => format!(" (line {line})"),
            None => String::new(),
        };
        if path == "." {
            format!("{message}{at}")
        } else {
            format!("{path}: {message}{at}")
        }
    })
}

/// `http://` or `https://`, a host, and an optional `:port`, with no path,
/// query, fragment or user information: what a URL's own path is joined to.
fn is_origin(origin: &str) -> bool {
    let Some(authority) = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    else {
        return false;
    };
    if authority.contains(['/', '?', '#', '@']) {
        return false;
    }
    let (host, port) = match authority.rsplit_once(':') {
        // An IPv6 literal's colons are inside its brackets.
        Some((host, port)) if host.ends_with(']') || !host.contains(':') => (host, Some(port)),
        _ => (authority, None),
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.parse::<u16>().is_ok());
    !host.is_empty() && port_ok
}

/// What serde cannot check: how keys relate, and what they point at.
fn check(config: &Config, root: &Path) -> Result<Launch, String> {
    for (i, prefix) in config.prerender.skip.iter().enumerate() {
        if !prefix.starts_with('/') {
            return Err(format!(
                "prerender.skip[{i}]: {prefix:?} is not a path; it starts with `/`"
            ));
        }
    }
    let app = &config.app;
    let launch = match (&app.package, &app.command) {
        (Some(package), None) => {
            if app.build.is_some() {
                return Err("app.build: only for `command`; cargo builds `package`".into());
            }
            Launch::Cargo {
                package: package.clone(),
                bin: app.bin.clone(),
                args: app.args.clone(),
            }
        }
        (None, Some(command)) => {
            if app.bin.is_some() {
                return Err("app.bin: only for `package`".into());
            }
            if !app.args.is_empty() {
                return Err("app.args: only for `package`; `command` has its own".into());
            }
            pattern::check(command, &[], "app.command")?;
            if let Some(build) = &app.build {
                pattern::check(build, &[], "app.build")?;
            }
            Launch::Command {
                command: command.clone(),
                build: app.build.clone(),
            }
        }
        (Some(_), Some(_)) => {
            return Err("app: set `package` or `command`, not both".into());
        }
        (None, None) => {
            return Err(
                "app: set `package` (a cargo package) or `command` (a shell command)".into(),
            );
        }
    };
    config.build.kind.check(&launch)?;
    if !app.ready.starts_with('/') {
        return Err(format!(
            "app.ready: {:?} is not a path starting with /",
            app.ready
        ));
    }

    if let Some(origin) = &config.site.origin
        && !is_origin(origin)
    {
        return Err(format!(
            "site.origin: {origin:?} is not an origin such as https://example.com (a scheme, a host and an optional port, with nothing after them)"
        ));
    }

    let assets = config.assets.as_ref().map(|assets| &assets.dir);
    let routes = config.routes.as_ref().map(|routes| &routes.dir);
    for (key, dir) in [("assets.dir", assets), ("routes.dir", routes)] {
        if let Some(dir) = dir
            && !root.join(dir).is_dir()
        {
            return Err(format!("{key}: {dir:?} is not a directory"));
        }
    }

    let mut names = BTreeSet::new();
    for (i, step) in config.steps.iter().enumerate() {
        if step.name.is_empty() {
            return Err(format!("steps[{i}].name: empty"));
        }
        if !names.insert(&step.name) {
            return Err(format!(
                "steps[{i}].name: {:?} is used by an earlier step",
                step.name
            ));
        }
        if step.build.is_none() && step.watch.is_none() && step.dev.is_none() {
            return Err(format!(
                "steps[{i}]: {:?} has no `build`, `watch` or `dev` command",
                step.name
            ));
        }
        for (key, command) in [
            ("build", &step.build),
            ("watch", &step.watch),
            ("dev", &step.dev),
        ] {
            if let Some(command) = command {
                pattern::check(command, &["assets"], &format!("steps[{i}].{key}"))?;
            }
        }
        if !step.on.is_empty() && step.dev.is_none() && step.watch.is_none() {
            return Err(format!(
                "steps[{i}].on: only for a `dev` or `watch` command, which {:?} has neither",
                step.name
            ));
        }
    }

    Ok(launch)
}

#[cfg(test)]
mod tests;
