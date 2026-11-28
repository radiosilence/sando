//! The asset staging directory: `[assets].dir` copied in, then each step's
//! `build` command run with `{assets}` naming it.
//!
//! It lives under `target/sando/` beside the configuration, which Rust
//! projects already ignore, and is rebuilt from nothing each time so a file
//! deleted from the source cannot linger.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, bail};
use sando::config::Project;

pub fn stage(project: &Project) -> anyhow::Result<PathBuf> {
    let staging = project.root.join("target/sando/assets");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)
            .with_context(|| format!("clearing {}", staging.display()))?;
    }
    std::fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;

    if let Some(assets) = &project.config.assets {
        copy_dir(&project.root.join(&assets.dir), &staging)?;
    }

    let placeholder = staging
        .to_str()
        .context("the staging directory's path is not UTF-8")?;
    for step in &project.config.steps {
        let Some(command) = &step.build else {
            continue;
        };
        let command = command.replace("{assets}", placeholder);
        eprintln!("sdo: step {}: {command}", step.name);
        let status = Command::new("sh")
            .arg("-c")
            .arg(&command)
            .current_dir(&project.root)
            .status()
            .with_context(|| format!("starting step {}", step.name))?;
        if !status.success() {
            bail!("step {} failed ({status})", step.name);
        }
    }
    Ok(staging)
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
