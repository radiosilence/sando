//! `sdo upgrade`: moves a repository to the latest askamastar, askama_datastar,
//! koan-kit-web, sando and `sdo` together, and checks that it compiles.
//!
//! What a repository has is read from its lockfiles, so it needs no
//! `Sando.toml`, and a dependency on a path, on git or patched to either is
//! left alone: none of those is locked from a registry. cargo says what is the
//! latest and rewrites the lockfiles. Only a requirement that does not admit
//! the latest is rewritten here, since `cargo update --breaking` is unstable.
//!
//! A result that cannot be used is undone: cargo finds no versions that go
//! together, or a lockfile has two of askama_datastar, whose types are then
//! two different types. One that does not compile is left, to be finished.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};

use anyhow::{Context as _, bail};
use ignore::WalkBuilder;
use semver::{Version, VersionReq};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item, Value};

use crate::routes::{self, Edit, shown};
use crate::{app, new, status};

const DATASTAR: &str = "askama_datastar";
const SANDO: &str = "sando";
/// What is moved, in the order it is named.
const CRATES: [&str; 4] = ["askamastar", DATASTAR, "koan-kit-web", SANDO];

/// `sdo` as a tool of mise's, and the tasks that sites include.
const TOOLS: [&str; 2] = ["github:radiosilence/sando", "cargo:sando-cli"];
const TASKS: &str = "radiosilence/sando.git//tasks?ref=";

/// What `--check` exits with when something is behind. Not 1, which is that it
/// could not tell, nor 2, which is clap's.
const BEHIND: u8 = 3;

type Latest = BTreeMap<&'static str, Version>;

pub fn run(check: bool) -> anyhow::Result<ExitCode> {
    let cwd = std::env::current_dir().context("reading the current directory")?;
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists());
    let files = Files::find(root.unwrap_or(&cwd))?;
    let latest = latest(&files.has()?)?;
    let behind = files.behind(&latest)?;
    if check {
        let _ = crate::print(|out| {
            behind.iter().try_for_each(|Behind { at, name, from }| {
                writeln!(out, "{}: {name} {from} -> {}", shown(at), latest[name])
            })
        })?;
        return Ok(if behind.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(BEHIND)
        });
    }
    if behind.is_empty() {
        status::say("Finished", "nothing to upgrade");
        return Ok(ExitCode::SUCCESS);
    }

    if let Err(error) = files.upgrade(&behind, &latest) {
        files.restore()?;
        return Err(error.context("nothing was changed"));
    }
    if !files.changed()? {
        status::say("Finished", "nothing can be upgraded yet");
        return Ok(ExitCode::SUCCESS);
    }
    let moved = files.moved(&behind, &latest)?;
    if let Some(fragment) = fragment(&files.root, &moved)? {
        status::say("Wrote", shown(&fragment));
    }
    let own = Version::parse(env!("CARGO_PKG_VERSION")).context("this sdo's version")?;
    if !files.routers.is_empty() && latest.get(SANDO).is_some_and(|latest| own < *latest) {
        status::warn(format_args!(
            "this is sdo {own}, and the latest may write the router differently"
        ));
    }

    let mut failed = Vec::new();
    for module in &files.routers {
        if let Err(error) = crate::run_routes(&module.with_extension(""), Edit::Module) {
            status::error(format_args!("{error:#}"));
            failed.push(shown(module));
        }
    }
    // One whose lockfile is as it was compiles as it did.
    for (lock, before) in &files.locks {
        if read(lock)? != *before && !compiles(lock, &moved)? {
            failed.push(shown(&lock.with_file_name("Cargo.toml")));
        }
    }
    let to = names(&moved, |step| format!("{} {}", step.name, step.to));
    if failed.is_empty() {
        status::say("Finished", format_args!("upgraded to {to}"));
        return Ok(ExitCode::SUCCESS);
    }
    let notes = notes(&files, &moved)?;
    let _ = crate::print(|out| write!(out, "{notes}"))?;
    bail!(
        "{} does not compile with {to}. The change is left in place, and what the changelogs say \
         of it is on stdout",
        failed.join(", ")
    )
}

/// The files that say which versions a repository is at, with their text as it
/// was.
struct Files {
    root: PathBuf,
    manifests: Vec<(PathBuf, String)>,
    locks: Vec<(PathBuf, String)>,
    mise: Vec<(PathBuf, String)>,
    /// The modules that `sdo` wrote, each from the directory it is named for.
    routers: Vec<PathBuf>,
}

/// Something that is not at the latest, and the file that says so.
struct Behind {
    at: PathBuf,
    name: &'static str,
    from: Version,
}

/// What one of [`CRATES`] went from and to.
struct Step {
    name: &'static str,
    from: Version,
    to: Version,
}

#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Locked>,
}

#[derive(Deserialize)]
struct Locked {
    name: String,
    version: Version,
    source: Option<String>,
    /// Each a name, with the version after it where there are several.
    #[serde(default)]
    dependencies: Vec<String>,
}

impl Locked {
    /// Which of [`CRATES`] this is, if it came from a registry.
    fn known(&self) -> Option<&'static str> {
        let source = self.source.as_deref()?;
        let is_registry = source.starts_with("registry+") || source.starts_with("sparse+");
        let name = CRATES.into_iter().find(|name| *name == self.name);
        name.filter(|_| is_registry)
    }

    fn needs(&self, other: &Self) -> bool {
        self.dependencies.iter().any(|dependency| {
            let mut words = dependency.split(' ');
            words.next() == Some(&other.name)
                && words
                    .next()
                    .is_none_or(|version| version == other.version.to_string())
        })
    }
}

impl Lock {
    fn parse(path: &Path, text: &str) -> anyhow::Result<Self> {
        toml::from_str(text).with_context(|| shown(path))
    }

    /// Those that depend on `package`, for a person to read.
    fn holders(&self, package: &Locked) -> String {
        let holders = self.package.iter().filter(|other| other.needs(package));
        let holders: Vec<_> = holders
            .map(|holder| format!("{} {}", holder.name, holder.version))
            .collect();
        holders.join(", ")
    }

    /// The names of what depends on any of `names`, however far away.
    fn dependents(&self, names: &[&str]) -> BTreeSet<&str> {
        let is_named = |package: &&Locked| names.contains(&&*package.name);
        let mut next: Vec<_> = self.package.iter().filter(is_named).collect();
        let mut found = BTreeSet::new();
        while let Some(package) = next.pop() {
            for other in self.package.iter().filter(|other| other.needs(package)) {
                if found.insert(&*other.name) {
                    next.push(other);
                }
            }
        }
        found
    }
}

impl Files {
    fn find(root: &Path) -> anyhow::Result<Self> {
        let mut files = Self {
            root: root.to_owned(),
            manifests: Vec::new(),
            locks: Vec::new(),
            mise: Vec::new(),
            routers: Vec::new(),
        };
        // Neither git's own directory nor another checkout inside this one.
        let walk = WalkBuilder::new(root)
            .hidden(false)
            .require_git(false)
            .sort_by_file_path(Path::cmp)
            .filter_entry(|entry| {
                entry.depth() == 0
                    || entry.file_name() != ".git" && !entry.path().join(".git").exists()
            })
            .build();
        for entry in walk {
            let entry = entry.context("looking through the repository")?;
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            let path = entry.into_path();
            let is_mise = path.ends_with("mise.toml")
                || path.ends_with(".mise.toml")
                || path.ends_with("mise/config.toml");
            if path.ends_with("Cargo.toml") {
                // Found by its manifest, since git may ignore it.
                let lock = path.with_file_name("Cargo.lock");
                if lock.is_file() {
                    let text = read(&lock)?;
                    files.locks.push((lock, text));
                }
                let text = read(&path)?;
                files.manifests.push((path, text));
            } else if is_mise {
                let text = read(&path)?;
                files.mise.push((path, text));
            } else if path.extension() == Some(OsStr::new("rs"))
                && path.with_extension("").is_dir()
                && routes::is_written(&read(&path)?)
            {
                files.routers.push(path);
            }
        }
        Ok(files)
    }

    /// Which of [`CRATES`] the repository takes from a registry.
    fn has(&self) -> anyhow::Result<BTreeSet<&'static str>> {
        let mut has = BTreeSet::new();
        for (path, text) in &self.locks {
            let lock = Lock::parse(path, text)?;
            has.extend(lock.package.iter().filter_map(Locked::known));
        }
        for (path, text) in &self.mise {
            pins(path, text, |_| {
                has.insert(SANDO);
                None
            })?;
        }
        Ok(has)
    }

    fn behind(&self, latest: &Latest) -> anyhow::Result<Vec<Behind>> {
        let mut behind = Vec::new();
        for (path, text) in &self.locks {
            for package in Lock::parse(path, text)?.package {
                if let Some(name) = package.known()
                    && package.version < latest[name]
                {
                    behind.push(Behind {
                        at: path.clone(),
                        name,
                        from: package.version,
                    });
                }
            }
        }
        for (path, text) in &self.mise {
            let mut from: Option<Version> = None;
            pins(path, text, |pin| {
                let new = moved(pin, &latest[SANDO])?;
                let (_, version, _) = parts(pin)?;
                from = Some(
                    from.take()
                        .map_or(version.clone(), |from| from.min(version)),
                );
                Some(new)
            })?;
            behind.extend(from.map(|from| Behind {
                at: path.clone(),
                name: SANDO,
                from,
            }));
        }
        Ok(behind)
    }

    fn upgrade(&self, behind: &[Behind], latest: &Latest) -> anyhow::Result<()> {
        for (path, text) in &self.manifests {
            write(path, text, &manifest(path, text, latest)?)?;
        }
        for (path, text) in &self.mise {
            write(
                path,
                text,
                &pins(path, text, |pin| moved(pin, &latest[SANDO]))?,
            )?;
        }
        for (path, _) in &self.locks {
            let here = behind.iter().filter(|behind| behind.at == *path);
            let specs: Vec<_> = here
                .map(|behind| format!("{}@{}", behind.name, behind.from))
                .collect();
            if specs.is_empty() {
                continue;
            }
            let status = app::cargo()
                .arg("update")
                .args(&specs)
                .current_dir(path.parent().unwrap_or(&self.root))
                .status()
                .context("starting cargo")?;
            if !status.success() {
                bail!("cargo update failed ({status}) for {}", shown(path));
            }
            let lock = Lock::parse(path, &read(path)?)?;
            one_datastar(&lock).with_context(|| shown(path))?;
            for package in &lock.package {
                if let Some(name) = package.known()
                    && package.version < latest[name]
                {
                    status::warn(format_args!(
                        "{} still has {name} {}, for {}",
                        shown(path),
                        package.version,
                        lock.holders(package)
                    ));
                }
            }
        }
        Ok(())
    }

    fn all(&self) -> impl Iterator<Item = &(PathBuf, String)> {
        self.manifests.iter().chain(&self.locks).chain(&self.mise)
    }

    fn restore(&self) -> anyhow::Result<()> {
        self.all()
            .try_for_each(|(path, text)| write(path, &read(path)?, text))
    }

    fn changed(&self) -> anyhow::Result<bool> {
        for (path, text) in self.all() {
            if read(path)? != *text {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What of `behind` is no longer there, each crate once.
    fn moved(&self, behind: &[Behind], latest: &Latest) -> anyhow::Result<Vec<Step>> {
        let mut steps: BTreeMap<&str, Step> = BTreeMap::new();
        for Behind { at, name, from } in behind {
            let mut to = latest[name].clone();
            if at.ends_with("Cargo.lock") {
                let lock = Lock::parse(at, &read(at)?)?;
                let now = lock.package.iter().filter(|p| p.known() == Some(*name));
                let now: Vec<_> = now.map(|package| package.version.clone()).collect();
                if now.contains(from) {
                    continue;
                }
                to = now.into_iter().max().unwrap_or(to);
            }
            let from = from.clone();
            let step = match steps.remove(name) {
                Some(step) => Step {
                    name,
                    from: from.min(step.from),
                    to: to.max(step.to),
                },
                None => Step { name, from, to },
            };
            steps.insert(name, step);
        }
        let in_order = CRATES.into_iter().filter_map(|name| steps.remove(name));
        Ok(in_order.collect())
    }
}

/// Refuses a lockfile with two versions of askama_datastar, and says what
/// needs the older one.
fn one_datastar(lock: &Lock) -> anyhow::Result<()> {
    let all = lock.package.iter().filter(|p| p.name == DATASTAR);
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| a.version.cmp(&b.version));
    let Some((newest, held)) = all.split_last().filter(|(_, held)| !held.is_empty()) else {
        return Ok(());
    };
    let held: Vec<_> = held
        .iter()
        .map(|package| format!("{} for {}", package.version, lock.holders(package)))
        .collect();
    bail!(
        "it would have two versions of {DATASTAR}: {}, and still {}",
        newest.version,
        held.join(", and ")
    )
}

fn read(path: &Path) -> anyhow::Result<String> {
    fs::read_to_string(path).with_context(|| format!("reading {}", shown(path)))
}

fn write(path: &Path, now: &str, text: &str) -> anyhow::Result<()> {
    if now == text {
        return Ok(());
    }
    fs::write(path, text).with_context(|| format!("writing {}", shown(path)))
}

/// The latest release of each, as cargo resolves a package that takes any. One
/// that needs an older version of another gets that beside it, so the highest
/// of each is the latest.
fn latest(names: &BTreeSet<&'static str>) -> anyhow::Result<Latest> {
    let mut latest = Latest::new();
    if names.is_empty() {
        return Ok(latest);
    }
    let dir = tempfile::tempdir().context("making a temporary directory")?;
    let mut manifest = DocumentMut::new();
    manifest["package"]["name"] = "latest".into();
    manifest["package"]["edition"] = "2024".into();
    manifest["lib"]["path"] = "lib.rs".into();
    for name in names {
        manifest["dependencies"][name] = "*".into();
    }
    fs::write(dir.path().join("Cargo.toml"), manifest.to_string())
        .and_then(|()| fs::write(dir.path().join("lib.rs"), ""))
        .context("writing a package to resolve")?;
    let status = app::cargo()
        .args(["generate-lockfile", "--quiet"])
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .status()
        .context("starting cargo")?;
    if !status.success() {
        bail!("cargo could not find the latest releases ({status})");
    }
    let path = dir.path().join("Cargo.lock");
    for package in Lock::parse(&path, &read(&path)?)?.package {
        if let Some(name) = package.known()
            && latest
                .get(name)
                .is_none_or(|other| *other < package.version)
        {
            latest.insert(name, package.version);
        }
    }
    if let Some(name) = names.iter().find(|name| !latest.contains_key(*name)) {
        bail!("cargo found no release of {name}");
    }
    Ok(latest)
}

/// A version as it is written: what is before it, itself, and how many of its
/// numbers there are.
fn parts(pin: &str) -> Option<(&str, Version, usize)> {
    let (before, version) = pin.split_at(pin.find(|c: char| c.is_ascii_digit())?);
    if !before.chars().all(|c| "^=~v ".contains(c)) {
        return None;
    }
    let count = version.split('.').count().min(3);
    let whole = format!("{version}{}", ".0".repeat(3 - count));
    Some((before, Version::parse(&whole).ok()?, count))
}

/// `pin` at `latest`, with as many numbers as it had, unless it is there or is
/// not a version.
fn moved(pin: &str, latest: &Version) -> Option<String> {
    let (before, version, count) = parts(pin)?;
    let numbers = [latest.major, latest.minor, latest.patch].map(|number| number.to_string());
    let new = numbers[..count].join(".");
    let is_there = version >= *latest || pin[before.len()..] == new;
    (!is_there).then(|| format!("{before}{new}"))
}

/// A manifest whose requirements admit `latest`.
fn manifest(path: &Path, text: &str, latest: &Latest) -> anyhow::Result<String> {
    if !latest.keys().any(|name| text.contains(name)) {
        return Ok(text.to_owned());
    }
    let mut document: DocumentMut = text.parse().with_context(|| shown(path))?;
    for table in new::dependencies(document.as_table_mut()) {
        for (key, dependency) in table.iter_mut() {
            let name = dependency.get("package").and_then(Item::as_str);
            let Some(latest) = latest.get(name.unwrap_or(key.get())) else {
                continue;
            };
            let is_elsewhere = ["path", "git", "registry", "registry-index"]
                .iter()
                .any(|from| dependency.get(from).is_some());
            if is_elsewhere {
                continue;
            }
            replace(version_of(dependency), |requirement| {
                let admits = VersionReq::parse(requirement).is_ok_and(|r| r.matches(latest));
                if admits {
                    None
                } else {
                    moved(requirement, latest)
                }
            });
        }
    }
    Ok(document.to_string())
}

/// A mise.toml with each version of `sdo` that it pins as `change` has it.
fn pins(
    path: &Path,
    text: &str,
    mut change: impl FnMut(&str) -> Option<String>,
) -> anyhow::Result<String> {
    if !text.contains("sando") {
        return Ok(text.to_owned());
    }
    let mut document: DocumentMut = text.parse().with_context(|| shown(path))?;
    let mut change = |pin: &str| parts(pin).and_then(|_| change(pin));
    if let Some(tools) = document.get_mut("tools").and_then(Item::as_table_like_mut) {
        for (key, tool) in tools.iter_mut() {
            if TOOLS.contains(&key.get()) {
                replace(version_of(tool), &mut change);
            }
        }
    }
    let includes = document
        .get_mut("task_config")
        .and_then(|config| config.get_mut("includes"))
        .and_then(Item::as_array_mut);
    for include in includes.into_iter().flat_map(|all| all.iter_mut()) {
        replace(Some(include), |include| {
            let (before, pin) = include.split_once(TASKS)?;
            Some(format!("{before}{TASKS}{}", change(pin)?))
        });
    }
    Ok(document.to_string())
}

/// Where the version is in `"1.2"` or `{ version = "1.2" }`, which is how both
/// cargo and mise have it.
fn version_of(item: &mut Item) -> Option<&mut Value> {
    if item.is_table_like() {
        item.get_mut("version")?.as_value_mut()
    } else {
        item.as_value_mut()
    }
}

/// Puts another string in the place of one, with what is around it kept.
fn replace(value: Option<&mut Value>, new: impl FnOnce(&str) -> Option<String>) {
    let Some(value) = value else { return };
    if let Some(new) = value.as_str().and_then(new) {
        let around = value.decor().clone();
        *value = new.into();
        *value.decor_mut() = around;
    }
}

/// Writes the changelog's entry, where the repository has one of fragments. It
/// is internal: what the move means to those who use the application is for a
/// person to say.
fn fragment(root: &Path, moved: &[Step]) -> anyhow::Result<Option<PathBuf>> {
    let (Some(first), true) = (moved.first(), root.join("changelog.d").is_dir()) else {
        return Ok(None);
    };
    let dir = root.join("changelog.d/unreleased/internal");
    let path = dir.join(format!("{}-{}.md", first.name, first.to));
    let entry = format!(
        "- **{}.** From {}.\n",
        names(moved, |step| format!("{} {}", step.name, step.to)),
        names(moved, |step| step.from.to_string())
    );
    fs::create_dir_all(&dir)
        .and_then(|()| fs::write(&path, entry))
        .with_context(|| format!("writing {}", shown(&path)))?;
    Ok(Some(path))
}

/// `one, two and three`.
fn names(moved: &[Step], name: impl Fn(&Step) -> String) -> String {
    let names: Vec<_> = moved.iter().map(name).collect();
    match &names[..] {
        [before @ .., last] if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => names.concat(),
    }
}

/// Whether the packages of a workspace that depend on what has moved compile,
/// their tests and examples included.
fn compiles(lock: &Path, moved: &[Step]) -> anyhow::Result<bool> {
    let dir = lock.parent().context("the lockfile's directory")?;
    let moved: Vec<_> = moved.iter().map(|step| step.name).collect();
    let lock = Lock::parse(lock, &read(lock)?)?;
    let dependents = lock.dependents(&moved);
    let mut packages = app::packages(dir, &["--no-deps"])?;
    packages.retain(|package| dependents.contains(&*package.name));
    if packages.is_empty() {
        return Ok(true);
    }
    let status = app::cargo()
        .args(["check", "--all-targets"])
        .args(packages.iter().flat_map(|package| ["-p", &package.id]))
        .current_dir(dir)
        .status()
        .context("starting cargo")?;
    Ok(status.success())
}

/// What the changelogs say between the versions. Each crate is published with
/// its own, so cargo has downloaded them.
fn notes(files: &Files, moved: &[Step]) -> anyhow::Result<String> {
    let mut packages = Vec::new();
    for (lock, before) in &files.locks {
        if read(lock)? != *before {
            let dir = lock.parent().unwrap_or(&files.root);
            packages.extend(app::packages(dir, &[])?);
        }
    }
    let mut notes = String::new();
    for Step { name, from, to } in moved {
        let to_text = to.to_string();
        let is_it = |package: &&app::Package| package.name == *name && package.version == to_text;
        let Some(package) = packages.iter().find(is_it) else {
            continue;
        };
        let said = match fs::read_to_string(package.dir()?.join("CHANGELOG.md")) {
            Ok(text) => between(&text, from, to),
            Err(_) => format!(
                "It is published without its changelog, which is in {}.",
                package.repository.as_deref().unwrap_or("its repository")
            ),
        };
        notes.push_str(&format!("# {name} {from} -> {to}\n\n{}\n\n", said.trim()));
    }
    Ok(notes)
}

/// The sections of a changelog for the versions after `from`, up to `to`.
fn between(changelog: &str, from: &Version, to: &Version) -> String {
    let mut is_in = false;
    let mut said = String::new();
    for line in changelog.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            is_in = Version::parse(heading.trim()).is_ok_and(|v| v > *from && v <= *to);
        }
        if is_in {
            said.push_str(line);
            said.push('\n');
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requirement_moves_only_when_it_does_not_admit_the_latest() {
        let before = r#"# The site.
[package]
name = "site"

[workspace.dependencies]
askama_datastar   =  "0.3.2" # the kit's too
sando = { version = "0.11.0", default-features = false }

[dependencies]
# The pages.
askamastar = "0.7.0"
kit = { package = "koan-kit-web", version = "0.22", features = [ "wash" ] }

[target.'cfg(unix)'.dev-dependencies]
askamastar = "=0.7.0"

[build-dependencies]
askama_datastar = { version = "0.2", path = "../datastar" }
koan-kit-web = { git = "https://example.com/kit", version = "0.21" }
sando.workspace = true
"#;
        let after = before
            .replace("0.7.0", "0.9.0")
            .replace("0.11.0", "0.12.1")
            .replace("\"0.22\"", "\"0.31\"");
        let latest = [
            ("askamastar", Version::new(0, 9, 0)),
            (DATASTAR, Version::new(0, 3, 4)),
            ("koan-kit-web", Version::new(0, 31, 2)),
            (SANDO, Version::new(0, 12, 1)),
        ]
        .into();
        let to = |text| manifest(Path::new("Cargo.toml"), text, &latest).expect("a manifest");
        assert_eq!(to(before), after);
        assert_eq!(to(&after), after);
    }

    #[test]
    fn a_pin_of_sdo_moves_with_the_tag_of_its_tasks() {
        let before = r#"[tools]
"github:radiosilence/sando" = { version = "0.12.0", minimum_release_age = "0" } # ours
"github:radiosilence/askama-analyzer" = "0.12.0"

[task_config]
includes = [
    "git::https://github.com/radiosilence/repo-tools.git//tasks?ref=main",
    # sando's
    "git::https://github.com/radiosilence/sando.git//tasks?ref=v0.12.0",
    "mise-tasks",
]
"#;
        let after = before
            .replace("{ version = \"0.12.0\"", "{ version = \"0.12.1\"")
            .replace("v0.12.0", "v0.12.1");
        let latest = Version::new(0, 12, 1);
        let to = |text: &str| {
            pins(Path::new("mise.toml"), text, |pin| moved(pin, &latest)).expect("a mise.toml")
        };
        assert_eq!(to(before), after);
        assert_eq!(to(&after), after);
        for alone in ["latest", "0.12", "0", "prefix:0.11", "1.0.0"] {
            let text = format!("[tools]\n\"github:radiosilence/sando\" = \"{alone}\"\n");
            assert_eq!(to(&text), text);
        }
        let tasks = before
            .replace("v0.12.0", "main")
            .replace("0.12.0", "latest");
        assert_eq!(to(&tasks), tasks);
    }

    #[test]
    fn a_changelog_is_read_between_two_versions() {
        let changelog = "# Changelog\n\n## 0.10.0\n\nten\n\n## 0.9.0\n\nnine\n\n## 0.8.0\n\n\
                         eight\n\n## 0.7.0\n\nseven\n";
        let said = between(changelog, &Version::new(0, 7, 0), &Version::new(0, 9, 0));
        assert_eq!(said, "## 0.9.0\n\nnine\n\n## 0.8.0\n\neight\n\n");
    }
}
