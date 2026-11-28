//! The asset pipeline: `[assets].dir` copied into a staging directory, each
//! step's `build` command run with `{assets}` naming it, as a single-quoted
//! shell word so a path with spaces or quotes stays one argument, and with
//! `SANDO_ASSETS` set to it; then everything staged hashed and published,
//! with its manifest, into the directory the app is given as `SANDO_ASSETS`.
//!
//! Steps write sources and the app reads published names, so the two are
//! separate directories, and a step that runs again (as Tailwind's watch
//! mode will under `sdo dev`) never finds a published file among its inputs.
//! Both live under `target/sando/` beside the configuration, which Rust
//! projects already ignore, and are rebuilt from nothing each time so a file
//! deleted from the source cannot linger.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, bail};
use sando::config::{Project, substitute};
use sando::pipeline::{Options, publish};

/// Stages and publishes the assets, returning the published directory.
pub fn build(project: &Project) -> anyhow::Result<PathBuf> {
    let staging = stage(project)?;
    let published = project.root.join("target/sando/public");
    let fixed = project
        .config
        .assets
        .as_ref()
        .map_or(&[][..], |a| a.fixed.as_slice());
    let options = Options {
        fixed,
        origin: project.config.site.origin.as_deref(),
    };
    let names = publish(&staging, &published, options)?;
    eprintln!("sdo: published {} assets", names.len());
    Ok(published)
}

fn stage(project: &Project) -> anyhow::Result<PathBuf> {
    let staging = project.root.join("target/sando/assets");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)
            .with_context(|| format!("clearing {}", staging.display()))?;
    }
    std::fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;

    if let Some(assets) = &project.config.assets {
        copy_dir(&project.root.join(&assets.dir), &staging)?;
    }

    let placeholder = quote(
        staging
            .to_str()
            .context("the staging directory's path is not UTF-8")?,
    );
    for step in &project.config.steps {
        let Some(command) = &step.build else {
            continue;
        };
        let command = substitute(command, "assets", &placeholder);
        eprintln!("sdo: step {}: {command}", step.name);
        let status = Command::new("sh")
            .arg("-c")
            .arg(&command)
            .current_dir(&project.root)
            .env("SANDO_ASSETS", &staging)
            .status()
            .with_context(|| format!("starting step {}", step.name))?;
        if !status.success() {
            bail!("step {} failed ({status})", step.name);
        }
    }
    Ok(staging)
}

/// `text` as one POSIX shell word: single quotes, inside which only a single
/// quote needs escaping, closed and reopened around `\'`.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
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
        let staging = stage(&project).expect("the step runs");
        assert!(
            staging.join("placeholder").is_file(),
            "{{assets}} named the staging directory"
        );
        assert!(
            staging.join("variable").is_file(),
            "SANDO_ASSETS named the staging directory"
        );
    }
}
