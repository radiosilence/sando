//! `sdo upgrade`: moves a repository to the latest askamastar, askama_datastar,
//! koan-kit-web, sando and `sdo` together, and checks that it compiles.
//!
//! The lockfiles say what a repository has, so it needs no `Sando.toml`, and a
//! dependency on a path or on git is left alone. cargo says what is the latest,
//! moves the lockfiles and names what holds a crate back. Only a requirement
//! that does not admit the latest is rewritten here, since `cargo update
//! --breaking` is unstable.
//!
//! Every lockfile ends with the latest of each and no other version, or the
//! whole change is undone: with two of askama_datastar, the markup of one is not
//! markup to the other. A result that does not compile is left, to be finished.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::{env, fs};

use anyhow::{Context as _, bail, ensure};
use semver::{Version, VersionReq};
use serde::Deserialize;
use toml_edit::{DocumentMut, Item};

use crate::routes::{self, Edit};
use crate::{app, new, status};

/// What is moved, in the order it is named, and where its releases say what
/// they change.
const CRATES: [(&str, &str); 4] = [
    (
        "askamastar",
        "https://github.com/radiosilence/askamastar/releases",
    ),
    (
        "askama_datastar",
        "https://github.com/radiosilence/askama-datastar/releases",
    ),
    (
        "koan-kit-web",
        "https://github.com/radiosilence/koan/blob/main/koan-kit-web/CHANGELOG.md",
    ),
    ("sando", "https://github.com/radiosilence/sando/releases"),
];

/// What is before the version of `sdo` in a mise.toml: the tool, and the tag of
/// its tasks.
const PINS: [&str; 3] = [
    "\"github:radiosilence/sando\" = \"",
    "\"github:radiosilence/sando\" = { version = \"",
    "radiosilence/sando.git//tasks?ref=v",
];

/// What `--check` exits with when something is behind. Not 1, which is that it
/// could not tell, nor 2, which is clap's.
const BEHIND: u8 = 3;

type Latest = BTreeMap<&'static str, Version>;

/// A file, and its text before anything was changed.
type Files = Vec<(PathBuf, String)>;

/// Something that is not at the latest, and the file that says so.
struct Behind {
    at: PathBuf,
    name: &'static str,
    from: Version,
}

pub fn run(check: bool) -> anyhow::Result<ExitCode> {
    let root = output(Command::new("git").args(["rev-parse", "--show-toplevel"]))?;
    env::set_current_dir(root.trim_end()).context("changing to the top of the repository")?;
    // An upgrade that did not compile is at the latest too, so that a second run
    // would find nothing to do and pass it.
    let status = ["status", "--porcelain", "--untracked-files=no"];
    ensure!(
        check || output(Command::new("git").args(status))?.is_empty(),
        "there are changes that are not committed, which may be an upgrade that did not compile: \
         commit them or undo them first"
    );
    let manifests = tracked("Cargo.toml")?;
    let locks = tracked("Cargo.lock")?;
    ensure!(
        !locks.is_empty(),
        "git tracks no Cargo.lock, which says what the repository has"
    );
    let mise = tracked("mise.toml")?;

    let latest = latest()?;
    let mut behind = Vec::new();
    for (path, text) in &locks {
        behind.extend(behind_in(path, text, &latest)?);
    }
    for (path, text) in &mise {
        let from = pins(text, &latest["sando"]).1;
        behind.extend(from.map(|from| Behind {
            at: path.clone(),
            name: "sando",
            from,
        }));
    }
    if check {
        let _ = crate::print(|out| {
            behind.iter().try_for_each(|Behind { at, name, from }| {
                writeln!(out, "{}: {name} {from} -> {}", at.display(), latest[name])
            })
        })?;
        return Ok(ExitCode::from(if behind.is_empty() { 0 } else { BEHIND }));
    }
    if behind.is_empty() {
        status::say("Finished", "nothing to upgrade");
        return Ok(ExitCode::SUCCESS);
    }

    // It writes the router as its own version does.
    let own: Version = env!("CARGO_PKG_VERSION").parse()?;
    ensure!(
        own >= latest["sando"],
        "this is sdo {own}, and the upgrade is for the latest to make: \
         mise x github:radiosilence/sando@{} -- sdo upgrade",
        latest["sando"]
    );
    if let Err(error) = change(&manifests, &locks, &mise, &latest) {
        for (path, text) in manifests.iter().chain(&locks).chain(&mise) {
            fs::write(path, text).with_context(|| format!("restoring {}", path.display()))?;
        }
        return Err(error.context("nothing was changed"));
    }
    let moved: Vec<_> = CRATES
        .into_iter()
        .filter_map(|(name, _)| {
            let from = behind.iter().filter(|b| b.name == name).map(|b| &b.from);
            Some((name, from.min()?, &latest[name]))
        })
        .collect();
    // A release can change how a page looks, which compiles.
    for (name, from, to) in &moved {
        let releases = CRATES.iter().find(|(of, _)| of == name);
        let releases = releases.map_or("", |(_, releases)| releases);
        status::say("Upgraded", format!("{name} {from} -> {to}, {releases}"));
    }
    fragment(&moved)?;
    for (module, text) in tracked("*.rs")? {
        let dir = module.with_extension("");
        if routes::is_written(&text) && dir.is_dir() {
            crate::run_routes(&dir, Edit::Module)
                .context("the change is left in place, without its router")?;
        }
    }
    for (manifest, _) in &manifests {
        let dir = manifest.parent().unwrap_or(Path::new(""));
        let lock = dir.ancestors().map(|dir| dir.join("Cargo.lock"));
        let is_moved = lock
            .filter_map(|lock| locks.iter().find(|(path, _)| *path == lock))
            .next()
            .is_some_and(|(path, _)| behind.iter().any(|b| b.at == *path));
        let text = read(manifest)?;
        // Any of them: what has moved may come by way of another.
        let has = CRATES.iter().any(|(name, _)| text.contains(name));
        if !is_moved || !has || !text.contains("[package]") {
            continue;
        }
        status::say("Checking", manifest.display());
        let status = app::cargo()
            .args(["check", "--all-targets"])
            .current_dir(Path::new(".").join(dir))
            .status()
            .context("starting cargo")?;
        if !status.success() {
            bail!(
                "{} does not compile with the latest releases. The change is left in place",
                manifest.display()
            );
        }
    }
    status::say("Finished", "it is at the latest releases, and compiles");
    Ok(ExitCode::SUCCESS)
}

/// The files of that name which git tracks, anywhere in the repository.
fn tracked(name: &str) -> anyhow::Result<Files> {
    let paths = output(Command::new("git").args(["ls-files", "-z", &format!(":(glob)**/{name}")]))?;
    let paths = paths.split_terminator('\0').map(PathBuf::from);
    // A link is to a file that has its own place.
    paths
        .filter(|path| path.is_file() && !path.is_symlink())
        .map(|path| read(&path).map(|text| (path, text)))
        .collect()
}

fn read(path: &Path) -> anyhow::Result<String> {
    fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

fn output(command: &mut Command) -> anyhow::Result<String> {
    let Output { status, stdout, .. } = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("starting {:?}", command.get_program()))?;
    ensure!(status.success(), "{command:?} failed ({status})");
    String::from_utf8(stdout).context("reading what it wrote")
}

/// The latest release of each, as `cargo info` has it from the home directory:
/// where there is a lockfile it answers from that, and a configuration in a
/// directory that others can write to would be theirs.
fn latest() -> anyhow::Result<Latest> {
    let home = env::home_dir().context("finding the home directory")?;
    let find = |(name, _)| {
        let said = output(
            app::cargo()
                .args(["info", "--quiet", "--color=never", name])
                .current_dir(&home),
        )?;
        let version = latest_in(&said).with_context(|| format!("the latest {name}"))?;
        Ok((name, version))
    };
    CRATES.into_iter().map(find).collect()
}

/// The version in what `cargo info` says. It says `0.3.3 (latest 0.3.5)` when
/// the latest needs a later Rust than the one that is running.
fn latest_in(said: &str) -> anyhow::Result<Version> {
    let version = said.lines().find_map(|line| line.strip_prefix("version: "));
    let version = version.context("cargo info names no version")?;
    ensure!(
        !version.contains("(latest "),
        "this Rust is too old for it: {version}"
    );
    let version: Version = version.parse()?;
    ensure!(
        version.pre.is_empty(),
        "{version} is not a release to move to"
    );
    Ok(version)
}

/// What a lockfile has from a registry that is not at the latest.
fn behind_in(path: &Path, text: &str, latest: &Latest) -> anyhow::Result<Vec<Behind>> {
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
    }
    let lock: Lock = toml::from_str(text).with_context(|| path.display().to_string())?;
    let behind = lock.package.into_iter().filter_map(|package| {
        let (name, latest) = latest.get_key_value(&*package.name)?;
        let is_behind = package.source?.starts_with("registry+") && package.version < *latest;
        is_behind.then(|| Behind {
            at: path.to_owned(),
            name,
            from: package.version,
        })
    });
    Ok(behind.collect())
}

fn change(manifests: &Files, locks: &Files, mise: &Files, latest: &Latest) -> anyhow::Result<()> {
    for (path, text) in manifests {
        fs::write(
            path,
            manifest(text, latest).with_context(|| path.display().to_string())?,
        )?;
    }
    for (path, text) in mise {
        fs::write(path, pins(text, &latest["sando"]).0)?;
    }
    for (path, text) in locks {
        let specs = |behind: Vec<Behind>| -> Vec<_> {
            let spec = |b: &Behind| format!("{}@{}", b.name, b.from);
            behind.iter().map(spec).collect()
        };
        let behind = specs(behind_in(path, text, latest)?);
        if behind.is_empty() {
            continue;
        }
        let dir = Path::new(".").join(path.with_file_name(""));
        let status = app::cargo()
            .arg("update")
            .args(&behind)
            .current_dir(&dir)
            .status()
            .context("starting cargo")?;
        ensure!(
            status.success(),
            "cargo update failed ({status}) for {}",
            path.display()
        );
        let now = read(path)?;
        if let Some(held) = specs(behind_in(path, &now, latest)?).first() {
            let holders = output(
                app::cargo()
                    .args([
                        "tree",
                        "--color=never",
                        "--workspace",
                        "--all-features",
                        "--target=all",
                        "--depth=1",
                        "--prefix=none",
                        "--invert",
                        held,
                    ])
                    .current_dir(&dir),
            )?;
            let holders: Vec<_> = holders.lines().skip(1).collect();
            bail!(
                "{} would still have {held}, for {}",
                path.display(),
                holders.join(", ")
            );
        }
        let datastars = now.matches("\nname = \"askama_datastar\"\n").count();
        ensure!(
            datastars < 2,
            "{} would have askama_datastar from two sources",
            path.display()
        );
    }
    Ok(())
}

/// A manifest whose requirements admit the latest, each with as many numbers as
/// it had.
fn manifest(text: &str, latest: &Latest) -> anyhow::Result<String> {
    let mut document: DocumentMut = text.parse()?;
    for table in new::dependencies(document.as_table_mut()) {
        for (key, dependency) in table.iter_mut() {
            let Some(latest) = latest.get(key.get()) else {
                continue;
            };
            if dependency.get("path").or(dependency.get("git")).is_some() {
                continue;
            }
            let version = if dependency.is_str() {
                Some(dependency)
            } else {
                dependency.get_mut("version")
            };
            let Some(version) = version.and_then(Item::as_value_mut) else {
                continue;
            };
            let required = version.as_str().unwrap_or_default();
            // One with an operator is somebody's decision, and is left to hold.
            if !required.chars().all(|c| c.is_ascii_digit() || c == '.')
                || VersionReq::parse(required)?.matches(latest)
            {
                continue;
            }
            let numbers = latest.to_string();
            let numbers: Vec<_> = numbers
                .split('.')
                .take(required.split('.').count())
                .collect();
            let around = version.decor().clone();
            *version = numbers.join(".").into();
            *version.decor_mut() = around;
        }
    }
    Ok(document.to_string())
}

/// A mise.toml with the versions of `sdo` that it pins at the latest, and the
/// last that was not.
fn pins(text: &str, latest: &Version) -> (String, Option<Version>) {
    let mut text = text.to_owned();
    let mut from = None;
    for before in PINS {
        let Some(start) = text.find(before).map(|at| at + before.len()) else {
            continue;
        };
        let end = text[start..]
            .find('"')
            .map_or(text.len(), |end| start + end);
        // `latest` is not a version.
        if let Ok(version) = text[start..end].parse()
            && version < *latest
        {
            text.replace_range(start..end, &latest.to_string());
            from = Some(version);
        }
    }
    (text, from)
}

/// Writes the changelog's entry, where the repository has one of fragments. It
/// is internal: what the move means to those who use the application is for a
/// person to say.
fn fragment(moved: &[(&str, &Version, &Version)]) -> anyhow::Result<()> {
    let (Some((name, _, to)), true) = (moved.first(), Path::new("changelog.d").is_dir()) else {
        return Ok(());
    };
    let to_all: Vec<_> = moved.iter().map(|(n, _, to)| format!("{n} {to}")).collect();
    let from_all: Vec<_> = moved.iter().map(|(_, from, _)| from.to_string()).collect();
    let path = format!("changelog.d/unreleased/internal/{name}-{to}.md");
    fs::create_dir_all("changelog.d/unreleased/internal")?;
    let entry = format!(
        "- **{}.** From {}.\n",
        to_all.join(", "),
        from_all.join(", ")
    );
    fs::write(&path, entry).with_context(|| format!("writing {path}"))?;
    status::say("Wrote", path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requirement_moves_only_when_it_does_not_admit_the_latest() {
        let before = r#"[workspace.dependencies]
askama_datastar   =  "0.3.2" # the kit's too
sando = { version = "0.11.0", default-features = false }

[dependencies]
# The pages.
askamastar = "0.7.0"
koan-kit-web = { version = "0.22", features = [ "wash" ] }

[build-dependencies]
askama_datastar = { version = "0.2", path = "../datastar" }
koan-kit-web = { git = "https://example.com/kit", version = "0.21" }
sando.workspace = true

[dev-dependencies]
askamastar = "0.7.1, <0.9"
koan-kit-web = "=0.21.0"
"#;
        let after = before
            .replace("0.7.0", "0.9.0")
            .replace("0.11.0", "0.12.1")
            .replace("\"0.22\"", "\"0.31\"");
        let latest = [
            ("askamastar", Version::new(0, 9, 0)),
            ("askama_datastar", Version::new(0, 3, 4)),
            ("koan-kit-web", Version::new(0, 31, 2)),
            ("sando", Version::new(0, 12, 1)),
        ]
        .into();
        assert_eq!(manifest(before, &latest).expect("a manifest"), after);
    }

    #[test]
    fn a_release_that_needs_a_later_rust_is_not_passed_over() {
        // Of cargo 1.95.0.
        let said = "cargo-platform\nCargo's representation of a target platform.\n\
                    version: 0.3.3 (latest 0.3.5)\nlicense: MIT OR Apache-2.0\nrust-version: 1.91\n\
                    documentation: https://docs.rs/cargo-platform\n\
                    repository: https://github.com/rust-lang/cargo\n\
                    crates.io: https://crates.io/crates/cargo-platform/0.3.3\n";
        assert!(latest_in(said).is_err());
        let said = said.replace(" (latest 0.3.5)", "");
        assert_eq!(latest_in(&said).expect("a version"), Version::new(0, 3, 3));
    }

    #[test]
    fn a_pin_of_sdo_moves_with_the_tag_of_its_tasks() {
        let before = r#"[tools]
"github:radiosilence/sando" = { version = "0.12.0", minimum_release_age = "0" }
"github:radiosilence/askama-analyzer" = "0.12.0"

[task_config]
includes = [
    "git::https://github.com/radiosilence/repo-tools.git//tasks?ref=main",
    "git::https://github.com/radiosilence/sando.git//tasks?ref=v0.12.0",
]
"#;
        let after = before
            .replace("{ version = \"0.12.0\"", "{ version = \"0.12.1\"")
            .replace("v0.12.0", "v0.12.1");
        let latest = Version::new(0, 12, 1);
        assert_eq!(
            pins(before, &latest),
            (after.clone(), Some(Version::new(0, 12, 0)))
        );
        assert_eq!(pins(&after, &latest), (after, None));
        let alone = before
            .replace("v0.12.0", "main")
            .replace("0.12.0", "latest");
        assert_eq!(pins(&alone, &latest), (alone, None));
    }
}
