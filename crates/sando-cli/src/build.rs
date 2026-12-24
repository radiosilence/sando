//! `sdo build`: the site as it is deployed, written to `dist/`.
//!
//! As pages, the app is run and crawled (`crawl`). As a binary or a Worker it
//! is only compiled, with `SANDO_EMBED` naming the published assets to its
//! build script, which writes them into the program as `EMBEDDED`. A binary
//! carries the files themselves. A Worker carries their names, and the files
//! go to `dist/` for Cloudflare to serve in front of it.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, bail};
use sando::config::{BuildAs, Launch, Project};
use sando::manifest::{self, HOUR, IMMUTABLE, Manifest};

use crate::headers::{self, Headers};
use crate::status::{plural, say};
use crate::{app, assets, crawl};

/// Builds the site, and says what was made in a line.
pub fn build(project: &Project, kind: BuildAs, cwd: &Path) -> anyhow::Result<String> {
    kind.check(&project.launch).map_err(anyhow::Error::msg)?;
    let (published, names) = assets::build(project)?;
    let dist = project.root.join("dist");
    let shown = |path: &Path| path.strip_prefix(cwd).unwrap_or(path).display().to_string();
    match (kind, &project.launch) {
        (BuildAs::Binary, Launch::Cargo { package, bin, .. }) => {
            let built = app::cargo_build(&project.root, package, bin.as_deref(), Some(&published))?;
            clear(&dist)?;
            let file = dist.join(built.file_name().context("the binary's name")?);
            let size = std::fs::copy(&built, &file)
                .with_context(|| format!("copying {} to {}", built.display(), file.display()))?;
            Ok(format!(
                "Built {} ({:.1} MB) with {} inside",
                shown(&file),
                size as f64 / 1e6,
                plural(names.len(), "asset", "assets"),
            ))
        }
        (BuildAs::Worker, Launch::Cargo { package, .. }) => {
            let dir = app::package_dir(&project.root, package)?;
            worker(&dir, &published)?;
            clear(&dist)?;
            let headers = place(&names, &published, &dist)?;
            write(&dist.join(headers::FILE), headers.as_bytes())?;
            Ok(format!(
                "Built {} and {} into {}",
                shown(&dir.join("build/index.js")),
                plural(names.len(), "asset", "assets"),
                shown(&dist)
            ))
        }
        // `check` has refused the others that cargo does not build.
        (BuildAs::Pages | BuildAs::Binary | BuildAs::Worker, _) => {
            let program = app::build(project)?;
            let summary = app::with_app(project, program, &published, |addr| {
                say("Crawling", format_args!("http://{addr}"));
                clear(&dist)?;
                crawl::crawl(addr, project, &dist)
            })?;
            Ok(format!(
                "Prerendered {} pages and {} assets into {}",
                summary.pages,
                summary.files,
                shown(&dist)
            ))
        }
    }
}

/// Compiles the package at `dir` as a Worker, with Cloudflare's own tool.
fn worker(dir: &Path, published: &Path) -> anyhow::Result<()> {
    say("Building", "the Worker, with worker-build");
    let status = Command::new("worker-build")
        .arg("--release")
        .current_dir(dir)
        .env(manifest::EMBED, published)
        .status();
    let status = match status {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            bail!("worker-build is not installed; `mise use cargo:worker-build` adds it")
        }
        status => status.context("starting worker-build")?,
    };
    if !status.success() {
        bail!("worker-build failed ({status})");
    }
    Ok(())
}

/// Copies the published assets to `dist`, and returns the `_headers` that has
/// them cached as `sando::Assets` would have.
fn place(names: &Manifest, published: &Path, dist: &Path) -> anyhow::Result<String> {
    let mut headers = Headers::default();
    for (name, file) in names {
        let from = published.join(file);
        let bytes = std::fs::read(&from).with_context(|| format!("reading {}", from.display()))?;
        write(&dist.join(file), &bytes)?;
        let cache = if name == file { HOUR } else { IMMUTABLE };
        headers.record(&format!("/{file}"), [("cache-control", cache)]);
    }
    headers.render()
}

/// Leaves `dist` empty.
fn clear(dist: &Path) -> anyhow::Result<()> {
    if dist.exists() {
        std::fs::remove_dir_all(dist).with_context(|| format!("clearing {}", dist.display()))?;
    }
    std::fs::create_dir_all(dist).with_context(|| format!("creating {}", dist.display()))
}

/// Writes a file and the directories it is in.
pub fn write(file: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(file, bytes).with_context(|| format!("writing {}", file.display()))
}
