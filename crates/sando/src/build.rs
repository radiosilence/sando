//! For an app's `build.rs`: `Sando.toml` as Rust constants.
//!
//! ```no_run
//! // build.rs
//! let project = sando::build::configure().expect("Sando.toml");
//! // project.ext::<MyTable>("name") reads the app's own [ext.name].
//! ```
//!
//! [`configure`] finds the configuration from the package's directory,
//! resolves it as `sdo` does, writes `$OUT_DIR/sando.rs` and tells cargo when
//! to run again. [`include_config!`](crate::include_config) includes the file.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::config::{Error, Project};
use crate::manifest::{self, Manifest, Pages};

/// Reads the package's `Sando.toml` and writes its constants to
/// `$OUT_DIR/sando.rs`. Returns the project, so the build script can read
/// its own `[ext.*]` table.
pub fn configure() -> Result<Project, Error> {
    write(|_| Ok(None))
}

/// [`configure`], for a program that carries its assets however it is built:
/// `EMBEDDED` is never `None`. Without `sdo build` to publish them, this
/// publishes the files of `[assets].dir` as `sdo` does.
///
/// It is for a site that another one has in it as a dependency, which cargo
/// alone compiles. `sdo dev` has nothing to show of a stylesheet that changed
/// in a program that carries one, so a site that is also run by itself does
/// this by a cargo feature, which the other turns on.
///
/// It runs no `[[steps]]`, and fails for a site whose assets need one.
#[cfg(feature = "pipeline")]
pub fn carry() -> Result<Project, Error> {
    write(|project| {
        let invalid = |message| Error::Invalid {
            path: project.root.join(crate::config::FILE),
            message,
        };
        let mut steps = project.config.steps.iter();
        if let Some(step) = steps.find(|step| step.build.is_some()) {
            return Err(invalid(format!(
                "steps: `{}` makes assets, which only sdo runs, so this site cannot carry them by itself",
                step.name
            )));
        }
        let published = env_path("OUT_DIR").join("sando-assets");
        let assets = project.config.assets.as_ref();
        let assets = assets.ok_or_else(|| invalid("there are no `[assets]` to carry".into()))?;
        let dir = project.root.join(&assets.dir);
        println!("cargo::rerun-if-changed={}", dir.display());
        let options = crate::pipeline::Options {
            fixed: &assets.fixed,
            origin: project.config.site.origin.as_deref(),
        };
        crate::pipeline::publish(&dir, &published, options)
            .map_err(|error| invalid(format!("assets: {error}")))?;
        Ok(Some(published))
    })
}

/// Writes the constants. The assets are those that `sdo build` published, or
/// else those in the directory that `publish` answers.
fn write(
    publish: impl FnOnce(&Project) -> Result<Option<PathBuf>, Error>,
) -> Result<Project, Error> {
    let start = env_path("CARGO_MANIFEST_DIR");
    let out = env_path("OUT_DIR");
    let file = crate::config::find(&start)?;
    // Before loading, so a fix to a broken file reruns the script.
    println!("cargo::rerun-if-changed={}", file.display());
    let project = Project::load(&file)?;
    for path in project.watched() {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    println!("cargo::rerun-if-env-changed={}", manifest::EMBED);
    let published = match std::env::var_os(manifest::EMBED) {
        Some(published) => Some(PathBuf::from(published)),
        None => publish(&project)?,
    };
    let embedded = match published {
        Some(published) => {
            let manifest = published.join(manifest::FILE);
            println!("cargo::rerun-if-changed={}", manifest.display());
            // A Worker's assets are served in front of it.
            let served_elsewhere =
                std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "wasm");
            Some(embedded(&published, &read(&manifest)?, !served_elsewhere))
        }
        None => None,
    };
    println!("cargo::rerun-if-env-changed={}", manifest::EMBED_PAGES);
    let prerendered = match std::env::var_os(manifest::EMBED_PAGES) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            let pages = dir.join(manifest::PAGES);
            println!("cargo::rerun-if-changed={}", pages.display());
            prerendered(&dir, &read(&pages)?)
        }
        None => "&[]".to_owned(),
    };
    let path = out.join("sando.rs");
    let source = generate(&project, embedded.as_deref(), &prerendered);
    std::fs::write(&path, source).map_err(|source| Error::Write { path, source })?;
    Ok(project)
}

fn read<T: DeserializeOwned>(manifest: &Path) -> Result<T, Error> {
    let text = std::fs::read_to_string(manifest).map_err(|source| Error::Read {
        path: manifest.to_owned(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|error| Error::Invalid {
        path: manifest.to_owned(),
        message: error.to_string(),
    })
}

/// The published assets as the value of `EMBEDDED`, with their bytes or by
/// name alone.
fn embedded(published: &Path, manifest: &Manifest, bytes: bool) -> String {
    let mut out = String::from("&[\n");
    for (name, file) in manifest {
        let bytes = if bytes {
            format!("Some(include_bytes!({:?}))", published.join(file))
        } else {
            "None".to_owned()
        };
        writeln!(
            out,
            "    ::sando::Embedded {{ name: {name:?}, published: {file:?}, bytes: {bytes} }},"
        )
        .ok();
    }
    out.push(']');
    out
}

/// The prerendered pages as the value of `PRERENDERED`, in the order of their
/// paths, which `sando::prerendered` finds one by.
fn prerendered(dir: &Path, pages: &Pages) -> String {
    let mut out = String::from("&[\n");
    for (path, page) in pages {
        let body = dir.join(&page.file);
        writeln!(
            out,
            "    ::sando::Prerendered {{ path: {path:?}, headers: &{:?}, body: include_bytes!({body:?}) }},",
            page.headers,
        )
        .ok();
    }
    out.push(']');
    out
}

/// Set by cargo for every build script, so absent only when this is called
/// from somewhere else, which is a misuse rather than a configuration error.
fn env_path(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            panic!("{name} is unset: sando::build::configure() runs in a build script")
        })
}

/// The constants, as Rust source. `{:?}` on a `str` writes a valid Rust
/// string literal, escapes included.
fn generate(project: &Project, embedded: Option<&str>, prerendered: &str) -> String {
    let mut out =
        String::from("// Generated by sando::build::configure() from Sando.toml. Do not edit.\n");
    // An application takes the ones it needs, and included in a private module
    // the rest would each be a warning, so each has a use here. An attribute
    // would be read as the application's own, which may forbid it.
    let mut constant = |doc: &str, name: &str, kind: &str, value: &str| {
        writeln!(
            out,
            "\n/// {doc}\npub const {name}: {kind} = {value};\nconst _: {kind} = {name};"
        )
        .ok();
    };

    if let Some(origin) = &project.config.site.origin {
        constant(
            "`[site].origin`: where the site is served.",
            "ORIGIN",
            "&str",
            &format!("{origin:?}"),
        );
    }

    if let Some(i18n) = &project.config.i18n {
        constant(
            "`[i18n].source`: the locale the templates are written in.",
            "SOURCE",
            "&str",
            &format!("{:?}", i18n.source),
        );
        constant(
            "`[i18n].fuzzy`: what a fuzzy translation does.",
            "FUZZY",
            "::sando::Fuzzy",
            &format!("::sando::Fuzzy::{:?}", i18n.fuzzy),
        );
        let mut locales = String::from("&[\n");
        for locale in &project.locales {
            let place = match &locale.place {
                Some(place) => format!("Some({place:?})"),
                None => "None".to_owned(),
            };
            writeln!(
                locales,
                "    ::sando::Locale {{ code: {:?}, name: {:?}, place: {place}, direction: ::sando::Direction::{:?}, prefix: {:?} }},",
                locale.code, locale.name, locale.direction, locale.prefix,
            )
            .ok();
        }
        locales.push(']');
        constant(
            "`[i18n].locales`, in the order listed.",
            "LOCALES",
            "&[::sando::Locale]",
            &locales,
        );
    }

    constant(
        "`[prerender].entries`, with `{locale}` expanded.",
        "ENTRIES",
        "&[&str]",
        &format!("&{:?}", project.entries),
    );
    constant(
        "The assets this program carries, for `sando::Assets::load`.",
        "EMBEDDED",
        "Option<&[::sando::Embedded]>",
        &embedded.map_or("None".to_owned(), |assets| format!("Some({assets})")),
    );
    constant(
        "The pages this program carries, for `sando::prerendered`.",
        "PRERENDERED",
        "&[::sando::Prerendered]",
        prerendered,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_embedded_asset_has_its_bytes_unless_it_is_served_elsewhere() {
        let manifest = Manifest::from([("style.css".to_owned(), "style.1a2b3c4d.css".to_owned())]);
        let published = Path::new("/site/public");
        assert_eq!(
            embedded(published, &manifest, true),
            "&[\n    ::sando::Embedded { name: \"style.css\", published: \"style.1a2b3c4d.css\", bytes: Some(include_bytes!(\"/site/public/style.1a2b3c4d.css\")) },\n]"
        );
        assert!(embedded(published, &manifest, false).contains("bytes: None"));
    }

    #[test]
    fn a_prerendered_page_has_its_headers_and_its_bytes() {
        let page = manifest::Page {
            file: "0.html".to_owned(),
            headers: vec![("x-quoted".to_owned(), "\"yes\"".to_owned())],
        };
        let pages = Pages::from([("/about".to_owned(), page)]);
        assert_eq!(
            prerendered(Path::new("/site/pages"), &pages),
            "&[\n    ::sando::Prerendered { path: \"/about\", headers: &[(\"x-quoted\", \"\\\"yes\\\"\")], body: include_bytes!(\"/site/pages/0.html\") },\n]"
        );
    }

    #[test]
    fn no_constant_has_to_be_used() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join(crate::config::FILE);
        std::fs::write(
            &file,
            "[site]\norigin = \"https://example.com\"\n\n[app]\npackage = \"site\"\n",
        )
        .expect("writing Sando.toml");
        let source = generate(&Project::load(&file).expect("it loads"), None, "&[]");
        for (name, kind) in [
            ("ORIGIN", "&str"),
            ("ENTRIES", "&[&str]"),
            ("EMBEDDED", "Option<&[::sando::Embedded]>"),
            ("PRERENDERED", "&[::sando::Prerendered]"),
        ] {
            assert!(
                source.contains(&format!("\npub const {name}: {kind} = ")),
                "{name} is there: {source}"
            );
            assert!(
                source.contains(&format!("\nconst _: {kind} = {name};\n")),
                "{name} has a use: {source}"
            );
        }
        assert!(!source.contains("#["), "no attribute: {source}");
    }
}
