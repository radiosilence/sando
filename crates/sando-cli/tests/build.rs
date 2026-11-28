//! `sdo build` end to end. On the example site: the assets are published at
//! hashed names with their references rewritten, and every page and asset
//! the crawl reaches is written to `dist/`. On sites whose app is Python's
//! static file server: which links the crawl follows, what fails it, and how
//! the app is stopped afterwards.
//!
//! The example is built into a target directory of its own, as in
//! `serve.rs`: the test's cargo holds the workspace's.

use std::path::Path;
use std::process::{Command, Output};

use sando::pipeline::hashed_name;

fn sdo_build(site: &Path) -> Output {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_sdo"))
        .arg("build")
        .current_dir(site)
        .env("CARGO_TARGET_DIR", workspace.join("target/e2e"))
        .output()
        .expect("running sdo build");
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    output
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// The value of the first `attribute="…"` in `html` whose value starts with
/// `prefix`.
fn attribute<'a>(html: &'a str, attribute: &str, prefix: &str) -> &'a str {
    let start = format!("{attribute}=\"{prefix}");
    let at = html
        .find(&start)
        .unwrap_or_else(|| panic!("no {start}… in {html}"));
    let value = &html[at + attribute.len() + 2..];
    &value[..value.find('"').expect("a closing quote")]
}

#[test]
fn build_crawls_the_example_into_dist_with_hashed_assets() {
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/minimal");
    let output = sdo_build(&site);
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.trim(),
        "Prerendered 3 pages and 3 assets into dist",
        "one line sums the crawl up"
    );

    let dist = site.join("dist");
    for page in ["index.html", "de-DE/index.html", "ar-EG/index.html"] {
        assert!(dist.join(page).is_file(), "{page} is written");
    }

    let home = read(&dist.join("index.html"));
    let stylesheet = attribute(&home, "href", "/style.");
    let css = read(&dist.join(stylesheet.trim_start_matches('/')));
    assert_eq!(
        stylesheet,
        format!("/{}", hashed_name("style.css", css.as_bytes())),
        "the stylesheet is named for the hash of what is published"
    );

    let source_mark = read(&site.join("assets/mark.svg"));
    let mark = hashed_name("mark.svg", source_mark.as_bytes());
    assert!(
        css.contains(&format!("url(/{mark})")),
        "the stylesheet names the image at its hashed name: {css}"
    );
    assert_eq!(
        read(&dist.join(&mark)),
        source_mark,
        "the crawl followed the stylesheet to the image"
    );
    assert!(
        dist.join("robots.txt").is_file(),
        "a fixed asset keeps its name"
    );
    assert!(
        !dist.join("style.css").exists(),
        "nothing is published under a source name"
    );
}

/// A site in a temporary directory whose app serves `files` (path,
/// contents) with Python's static file server, with `config` added to its
/// `Sando.toml`.
fn static_site(config: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let command =
        r#"exec python3 -m http.server --bind 127.0.0.1 --directory site "${SANDO_ADDR##*:}""#;
    std::fs::write(
        dir.path().join("Sando.toml"),
        format!("{config}\n[app]\ncommand = {command:?}\n"),
    )
    .expect("writing Sando.toml");
    for (name, body) in files {
        let path = dir.path().join("site").join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creating a directory");
        std::fs::write(path, body).expect("writing a file");
    }
    dir
}

#[test]
fn the_crawl_follows_pages_stylesheets_manifests_and_entries_on_the_app_alone() {
    let site = static_site(
        "[site]\norigin = \"https://example.com\"\n\n[prerender]\nentries = [\"/unlinked.txt\"]\n",
        &[
            (
                "index.html",
                r#"<link rel="stylesheet" href="css/site.css"><link rel="manifest" href="/manifest.json">
<a href="https://example.com/about/">About</a> <a href="https://elsewhere.example/">Away</a>
<img srcset="/small.png 1x, /large.png 2x"> <a href="mailto:me@example.com">Mail</a>"#,
            ),
            (
                "about/index.html",
                r#"<a href="../">Home</a> <a href="../with space.txt">Space</a>"#,
            ),
            ("css/site.css", "body{background:url(../bg.png)}"),
            (
                "manifest.json",
                r#"{"display":"standalone","icons":[{"src":"icon.png"}]}"#,
            ),
            ("bg.png", "bg"),
            ("icon.png", "icon"),
            ("small.png", "small"),
            ("large.png", "large"),
            ("unlinked.txt", "declared"),
            (
                "with space.txt",
                "encoded on the way out, decoded on the way in",
            ),
            ("orphan.txt", "nothing links this"),
        ],
    );
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    let dist = site.path().join("dist");
    for file in [
        "index.html",
        "about/index.html",
        "css/site.css",
        "manifest.json",
        "bg.png",
        "icon.png",
        "small.png",
        "large.png",
        "unlinked.txt",
        "with space.txt",
    ] {
        assert!(dist.join(file).is_file(), "{file} is written");
    }
    assert!(
        !dist.join("orphan.txt").exists(),
        "what nothing links and no entry names is not written"
    );
}

#[test]
fn a_broken_link_fails_the_build_naming_where_it_was_found() {
    let site = static_site(
        "",
        &[
            ("index.html", r#"<a href="/about/">About</a>"#),
            ("about/index.html", r#"<a href="/missing">Missing</a>"#),
        ],
    );
    let output = sdo_build(site.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "sdo build fails: {}",
        output.status
    );
    assert!(
        stderr.contains("/missing (404 Not Found), linked from /about/"),
        "the failure names the path, its status and the page linking it: {stderr}"
    );
}

#[test]
fn a_redirect_fails_the_build_rather_than_being_followed() {
    // Python's server redirects a directory asked for without its slash.
    let site = static_site(
        "",
        &[
            ("index.html", r#"<a href="/about">About</a>"#),
            ("about/index.html", "About"),
        ],
    );
    let output = sdo_build(site.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "sdo build fails: {}",
        output.status
    );
    assert!(
        stderr.contains("/about (301 Moved Permanently)"),
        "a redirect is not a page: {stderr}"
    );
}

#[test]
fn an_entry_that_cannot_be_fetched_fails_the_build() {
    let site = static_site(
        "[prerender]\nentries = [\"/declared.txt\"]\n",
        &[("index.html", "Home")],
    );
    let output = sdo_build(site.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "sdo build fails: {}",
        output.status
    );
    assert!(
        stderr.contains("/declared.txt (404 Not Found), linked from [prerender].entries"),
        "{stderr}"
    );
}

/// A site whose app is Python's static file server serving `index.html`,
/// with `handlers` run first: Python that sets signal handlers, each writing
/// the signal's name to `signal` before exiting.
fn signalled_site(handlers: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(
        dir.path().join("Sando.toml"),
        "[app]\ncommand = \"exec python3 server.py\"\n",
    )
    .expect("writing Sando.toml");
    std::fs::write(
        dir.path().join("server.py"),
        format!(
            r#"import functools, http.server, os, signal

def record(number, frame):
    with open("signal", "w") as f:
        f.write(signal.Signals(number).name)
    os._exit(0)

{handlers}
port = int(os.environ["SANDO_ADDR"].rsplit(":", 1)[1])
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory="site")
http.server.HTTPServer(("127.0.0.1", port), handler).serve_forever()
"#
        ),
    )
    .expect("writing server.py");
    std::fs::create_dir(dir.path().join("site")).expect("creating the site");
    std::fs::write(dir.path().join("site/index.html"), "Home").expect("writing a page");
    dir
}

#[test]
fn the_app_is_stopped_with_sigint_once_the_crawl_is_done() {
    let site = signalled_site(
        "signal.signal(signal.SIGINT, record)\nsignal.signal(signal.SIGTERM, record)",
    );
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    assert_eq!(
        read(&site.path().join("signal")),
        "SIGINT",
        "SIGINT says the crawl is done; SIGTERM would ask a service to drain"
    );
}

#[test]
fn an_app_that_ignores_sigint_is_stopped_with_sigterm() {
    let site = signalled_site(
        "signal.signal(signal.SIGINT, signal.SIG_IGN)\nsignal.signal(signal.SIGTERM, record)",
    );
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    assert_eq!(read(&site.path().join("signal")), "SIGTERM");
}
