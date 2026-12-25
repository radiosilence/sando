//! `sdo build`: the site as it is deployed, written to `dist/`.
//!
//! As pages, the app is run and crawled (`crawl`). As a binary or a Worker it
//! is only compiled, with `SANDO_EMBED` naming the published assets to its
//! build script, which writes them into the program as `EMBEDDED`. A binary
//! carries the files themselves. A Worker carries their names, and the files
//! go to `dist/` for Cloudflare to serve in front of it. With
//! `[prerender].enabled` the app is also run, and the pages that are the same
//! for everyone go where the assets do (`ahead`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, bail, ensure};
use memchr::memmem;
use sando::config::{BuildAs, Launch, Project};
use sando::manifest::{self, HOUR, IMMUTABLE, Manifest};

use crate::ahead::Ahead;
use crate::app::Program;
use crate::headers::{self, Headers};
use crate::status::{plural, say, warn};
use crate::{ahead, app, assets, crawl};

const UNCARRIED: &str = "the program does not carry its assets: its build script has to call sando::build::configure(), and the app to read them with sando::Assets::load(EMBEDDED)";

/// Builds the site, and says what was made in a line.
pub fn build(project: &Project, kind: BuildAs, cwd: &Path) -> anyhow::Result<String> {
    kind.check(&project.launch).map_err(anyhow::Error::msg)?;
    let (published, names) = assets::build(project)?;
    let dist = project.root.join("dist");
    let shown = |path: &Path| path.strip_prefix(cwd).unwrap_or(path).display().to_string();
    match (kind, &project.launch) {
        (BuildAs::Binary, Launch::Cargo { package, bin, .. }) => {
            let assets = (manifest::EMBED, published.as_path());
            let cargo =
                |embed: &[_]| app::cargo_build(&project.root, package, bin.as_deref(), embed);
            let mut built = cargo(&[assets])?;
            ensure!(carries(&built, &names)?, UNCARRIED);
            let pages = draw_ahead(project, || Ok(built.clone()), &published, &names)?;
            if let Some(pages) = &pages {
                let dir = project.root.join("target/sando/pages");
                ahead::stage(pages, &dir)?;
                built = cargo(&[assets, (manifest::EMBED_PAGES, &dir)])?;
                ahead::check_carried(&built, pages)?;
            }
            clear(&dist)?;
            let file = dist.join(built.file_name().context("the binary's name")?);
            let size = std::fs::copy(&built, &file)
                .with_context(|| format!("copying {} to {}", built.display(), file.display()))?;
            Ok(format!(
                "Built {} ({:.1} MB) with {} inside",
                shown(&file),
                size as f64 / 1e6,
                what(&names, pages.as_deref()),
            ))
        }
        (BuildAs::Worker, Launch::Cargo { package, bin, .. }) => {
            // The program that `sdo dev` runs has the same pages, and needs no
            // Cloudflare to answer.
            let program = || app::cargo_build(&project.root, package, bin.as_deref(), &[]);
            let pages = draw_ahead(project, program, &published, &names)?;
            let package = app::find_package(&project.root, package)?;
            let dir = package.dir()?;
            worker(dir, &published)?;
            // Not an error: one whose pages link only `[assets].fixed` files,
            // which Cloudflare serves by the names they have, needs no others.
            if !carries(&dir.join("build/index_bg.wasm"), &names)? {
                warn(UNCARRIED);
            }
            clear(&dist)?;
            let headers = place(
                &names,
                &published,
                pages.as_deref().unwrap_or_default(),
                &dist,
            )?;
            write(&dist.join(headers::FILE), headers.as_bytes())?;
            Ok(format!(
                "Built {} and {} into {}",
                shown(&dir.join("build/index.js")),
                what(&names, pages.as_deref()),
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

/// The pages that `program` says are the same for everyone, if the site is to
/// have them drawn ahead.
fn draw_ahead(
    project: &Project,
    program: impl FnOnce() -> anyhow::Result<PathBuf>,
    published: &Path,
    names: &Manifest,
) -> anyhow::Result<Option<Vec<Ahead>>> {
    let Launch::Cargo { args, .. } = &project.launch else {
        return Ok(None);
    };
    if !project.config.prerender.enabled {
        return Ok(None);
    }
    let program = Program::Binary(program()?, args.clone());
    let pages = app::with_app(project, program, published, |addr| {
        ahead::pages(addr, project, names)
    })?;
    Ok(Some(pages))
}

/// What goes with the program, for the line that says what was built.
fn what(names: &Manifest, pages: Option<&[Ahead]>) -> String {
    let assets = plural(names.len(), "asset", "assets");
    match pages {
        Some(pages) => format!("{assets} and {}", ahead::count(pages)),
        None => assets,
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

/// Whether the program at `path` was built with the assets `names` lists.
/// Without them it would start, and fail or serve pages that lack them only
/// where it is deployed.
fn carries(path: &Path, names: &Manifest) -> anyhow::Result<bool> {
    // A hashed name is in no program by chance, and they are carried together.
    let Some(name) = names
        .iter()
        .find_map(|(name, file)| (name != file).then_some(file))
    else {
        return Ok(true);
    };
    let program = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(memmem::find(&program, name.as_bytes()).is_some())
}

/// Copies the published assets and the prerendered pages to `dist`, and returns
/// the `_headers` that has the assets cached as `sando::Assets` would have and
/// the pages answered as the app did, followed by the site's own if that is one
/// of the assets.
fn place(
    names: &Manifest,
    published: &Path,
    pages: &[Ahead],
    dist: &Path,
) -> anyhow::Result<String> {
    let mut headers = Headers::default();
    let mut own = String::new();
    for (name, file) in names {
        let from = published.join(file);
        let bytes = std::fs::read(&from).with_context(|| format!("reading {}", from.display()))?;
        if file == headers::FILE {
            own =
                String::from_utf8(bytes).with_context(|| format!("reading {}", from.display()))?;
            continue;
        }
        write(&dist.join(file), &bytes)?;
        let cache = if name == file { HOUR } else { IMMUTABLE };
        headers.record(&format!("/{file}"), [("cache-control", cache)]);
    }
    for page in pages {
        let file = dist.join(ahead::file(&page.path).trim_start_matches('/'));
        ensure!(
            !file.exists(),
            "{} and an asset would both be {}",
            page.path,
            file.display()
        );
        write(&file, &page.body)?;
        let sent = page.headers.iter();
        headers.record(&page.path, sent.map(|(name, value)| (&**name, &**value)));
    }
    headers.render(&own)
}

/// Leaves `dist` empty.
pub fn clear(dist: &Path) -> anyhow::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_without_its_assets_is_known() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let program = dir.path().join("site");
        let hashed = [("style.css".to_owned(), "style.1a2b3c4d.css".to_owned())];
        let names = Manifest::from_iter(hashed);
        std::fs::write(&program, b"\0/style.1a2b3c4d.css\0").expect("writing a program");
        assert!(carries(&program, &names).expect("reading it"));
        std::fs::write(&program, b"\0style.css\0").expect("writing a program");
        assert!(!carries(&program, &names).expect("reading it"));
        assert!(carries(&program, &Manifest::default()).expect("there is nothing to carry"));
    }

    #[test]
    fn a_sites_own_headers_follow_those_of_its_assets() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (published, dist) = (dir.path().join("public"), dir.path().join("dist"));
        write(&published.join("style.1a2b3c4d.css"), b"p{}").expect("an asset");
        write(
            &published.join("_headers"),
            b"/*\n  x-frame-options: DENY\n",
        )
        .expect("rules");
        let names = Manifest::from_iter([
            ("_headers".to_owned(), "_headers".to_owned()),
            ("style.css".to_owned(), "style.1a2b3c4d.css".to_owned()),
        ]);
        let rules = place(&names, &published, &[], &dist).expect("both are placed");
        assert!(
            rules.starts_with("/style.1a2b3c4d.css\n  cache-control: "),
            "{rules}"
        );
        assert!(
            rules.ends_with("\n/*\n  x-frame-options: DENY\n"),
            "{rules}"
        );
        assert!(dist.join("style.1a2b3c4d.css").is_file());
    }
}
