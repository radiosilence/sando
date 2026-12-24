//! The asset pipeline: `[assets].dir` copied into a staging directory, each
//! step's `build` command run with `{assets}` naming it, as a single-quoted
//! shell word so a path with spaces or quotes stays one argument, and with
//! `SANDO_ASSETS` set to it; then everything staged hashed and published,
//! with its manifest, into the directory the app is given as `SANDO_ASSETS`.
//!
//! Steps write sources and the app reads published names, so the two are
//! separate directories, and a step that runs again (as Tailwind's watch
//! mode does under `sdo dev`) never finds a published file among its inputs.
//! Both live under `target/sando/` beside the configuration, which Rust
//! projects already ignore. `sdo build` and `sdo serve` rebuild them from
//! nothing each time, so a file deleted from the source cannot linger;
//! `sdo dev` has a pair of its own under `target/sando/dev/`, so a build run
//! beside it cannot empty the directory its app is reading.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, bail};
use sando::config::{Project, substitute};
use sando::manifest::Manifest;
use sando::pipeline::{Options, publish};

/// Stages and publishes the assets, returning the published directory and
/// what each is called there.
pub fn build(project: &Project) -> anyhow::Result<(PathBuf, Manifest)> {
    let staging = project.root.join("target/sando/assets");
    stage(project, &staging)?;
    let published = project.root.join("target/sando/public");
    let names = publish(&staging, &published, options(project))?;
    crate::status::say(
        "Published",
        crate::status::plural(names.len(), "asset", "assets"),
    );
    Ok((published, names))
}

/// How the configuration asks for the assets to be published.
pub fn options(project: &Project) -> Options<'_> {
    let fixed = project
        .config
        .assets
        .as_ref()
        .map_or(&[][..], |a| a.fixed.as_slice());
    Options {
        fixed,
        origin: project.config.site.origin.as_deref(),
    }
}

/// Empties `staging`, copies `[assets].dir` into it and runs each step's
/// `build` command there. The directory itself is kept, so a watch on it
/// (`sdo dev`'s, a step's) still sees what is written there afterwards.
pub fn stage(project: &Project, staging: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(staging).with_context(|| format!("creating {}", staging.display()))?;
    let entries =
        std::fs::read_dir(staging).with_context(|| format!("reading {}", staging.display()))?;
    for entry in entries {
        let path = entry
            .with_context(|| format!("reading {}", staging.display()))?
            .path();
        let removed = if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.with_context(|| format!("clearing {}", path.display()))?;
    }

    if let Some(assets) = &project.config.assets {
        copy_dir(&project.root.join(&assets.dir), staging)?;
    }

    for step in &project.config.steps {
        let Some(written) = &step.build else {
            continue;
        };
        let command = step_command(written, staging)?;
        crate::status::say("Running", format_args!("{}: {written}", step.name));
        let mut shell = Command::new("sh");
        shell
            .arg("-c")
            .arg(&command)
            .current_dir(&project.root)
            .env("SANDO_ASSETS", staging);
        let status = labelled(&mut shell, &step.name)
            .with_context(|| format!("starting step {}", step.name))?;
        if !status.success() {
            bail!("step {} failed ({status})", step.name);
        }
    }
    Ok(())
}

/// Runs `command` to the end, each line of its output labelled with `label`.
pub fn labelled(command: &mut Command, label: &str) -> std::io::Result<std::process::ExitStatus> {
    use std::io::BufRead as _;
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn()?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let copy = |from: Box<dyn std::io::Read + Send>| {
        let mut reader = std::io::BufReader::new(from);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            crate::status::labelled(label, &String::from_utf8_lossy(&line));
            line.clear();
        }
    };
    std::thread::scope(|scope| {
        if let Some(stdout) = stdout {
            scope.spawn(|| copy(Box::new(stdout)));
        }
        if let Some(stderr) = stderr {
            scope.spawn(|| copy(Box::new(stderr)));
        }
        child.wait()
    })
}

/// A step's command with `{assets}` naming the staging directory.
pub fn step_command(command: &str, staging: &Path) -> anyhow::Result<String> {
    let placeholder = quote(
        staging
            .to_str()
            .context("the staging directory's path is not UTF-8")?,
    );
    Ok(substitute(command, "assets", &placeholder))
}

/// `text` as one POSIX shell word: single quotes, inside which only a single
/// quote needs escaping, closed and reopened around `\'`.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Brings one changed path under `[assets].dir` (`source`) into `staging`:
/// a file is copied when its bytes differ from the staged copy, a directory
/// is copied whole, and a path that no longer exists is removed.
pub fn sync(source: &Path, staging: &Path, changed: &Path) -> anyhow::Result<()> {
    let Ok(relative) = changed.strip_prefix(source) else {
        return Ok(());
    };
    let target = staging.join(relative);
    if changed.is_dir() {
        // Replaced whole, so a file the new directory lacks goes with it.
        if target.is_dir() && target != staging {
            std::fs::remove_dir_all(&target)
                .with_context(|| format!("clearing {}", target.display()))?;
        }
        std::fs::create_dir_all(&target)
            .with_context(|| format!("creating {}", target.display()))?;
        return copy_dir(changed, &target);
    }
    match std::fs::read(changed) {
        Ok(bytes) => {
            if std::fs::read(&target).ok().as_deref() == Some(bytes.as_slice()) {
                return Ok(());
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("creating {}", parent.display()))?;
            }
            std::fs::write(&target, bytes).with_context(|| format!("writing {}", target.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let removed = if target.is_dir() {
                std::fs::remove_dir_all(&target)
            } else {
                std::fs::remove_file(&target)
            };
            match removed {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(error).with_context(|| format!("removing {}", target.display()))
                }
                _ => Ok(()),
            }
        }
        Err(error) => Err(error).with_context(|| format!("reading {}", changed.display())),
    }
}

fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    let entries = std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("reading {}", from.display()))?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            std::fs::create_dir_all(&target)
                .with_context(|| format!("creating {}", target.display()))?;
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).with_context(|| {
                format!("copying {} to {}", entry.path().display(), target.display())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_staging_path_with_spaces_and_quotes_reaches_a_step_as_one_word() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path().join("it's a site");
        std::fs::create_dir_all(&root).expect("creating the site");
        std::fs::write(
            root.join("Sando.toml"),
            r#"[app]
package = "hello"

[[steps]]
name = "touch"
build = "touch {assets}/placeholder && touch \"$SANDO_ASSETS/variable\""
"#,
        )
        .expect("writing Sando.toml");
        let project = Project::discover(&root).expect("a valid configuration");
        let staging = root.join("target/sando/assets");
        stage(&project, &staging).expect("the step runs");
        assert!(
            staging.join("placeholder").is_file(),
            "{{assets}} named the staging directory"
        );
        assert!(
            staging.join("variable").is_file(),
            "SANDO_ASSETS named the staging directory"
        );
    }

    #[test]
    fn a_changed_source_asset_is_copied_and_a_removed_one_unstaged() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (source, staging) = (dir.path().join("assets"), dir.path().join("staging"));
        std::fs::create_dir_all(source.join("fonts")).expect("creating the source");
        std::fs::create_dir_all(&staging).expect("creating staging");
        std::fs::write(source.join("fonts/mono.woff2"), "font").expect("writing a font");
        std::fs::write(source.join("logo.svg"), "<svg/>").expect("writing a logo");

        sync(&source, &staging, &source.join("logo.svg")).expect("copying a file");
        sync(&source, &staging, &source.join("fonts")).expect("copying a directory");
        assert_eq!(
            std::fs::read_to_string(staging.join("logo.svg")).expect("the staged logo"),
            "<svg/>"
        );
        assert!(staging.join("fonts/mono.woff2").is_file());

        std::fs::remove_file(source.join("logo.svg")).expect("removing the logo");
        sync(&source, &staging, &source.join("logo.svg")).expect("unstaging a file");
        assert!(!staging.join("logo.svg").exists());
        std::fs::remove_dir_all(source.join("fonts")).expect("removing the fonts");
        sync(&source, &staging, &source.join("fonts")).expect("unstaging a directory");
        assert!(!staging.join("fonts").exists());
    }
}
