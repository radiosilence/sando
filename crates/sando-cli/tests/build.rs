//! `sdo build` end to end. On the example site: the assets are published at
//! hashed names with their references rewritten, and every page and asset
//! the crawl reaches is written to `dist/`. On sites whose app is the
//! stand-in static file server in `stub`: which links the crawl follows, what
//! fails it, and how the app is stopped afterwards. As a binary, the example
//! runs with nothing beside it.
//!
//! The example is built into a target directory of its own, as in
//! `serve.rs`: the test's cargo holds the workspace's.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Output};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

mod stub;

use stub::{Stub, free_addr};

use sando::pipeline::hashed_name;

/// Held while a test builds the example where it is: a build stages into
/// `target/sando/` and empties `dist/`, both beside `Sando.toml`.
static EXAMPLE: Mutex<()> = Mutex::new(());

fn sdo_build(site: &Path) -> Output {
    sdo_build_as(site, &[])
}

fn sdo_build_as(site: &Path, args: &[&str]) -> Output {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO_BIN_EXE_sdo"))
        .arg("build")
        .args(args)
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
    let _held = EXAMPLE.lock().unwrap_or_else(PoisonError::into_inner);
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/axum");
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

/// A site in a temporary directory whose app is the stand-in serving `files`
/// (path, contents), with `config` added to its `Sando.toml`.
fn static_site(config: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    static_site_with("", config, files)
}

/// The same, with `header` in every answer.
fn static_site_with(header: &str, config: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let command = Stub {
        dir: "site",
        header,
        ..Stub::default()
    }
    .command();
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
    // The stand-in redirects a directory asked for without its slash.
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

/// A site whose app is the stand-in serving `index.html`, writing the name
/// of a signal in `record` to `signal` before exiting on it, and ignoring
/// those in `ignore`.
fn signalled_site(record: &[&str], ignore: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let command = Stub {
        dir: "site",
        record,
        ignore,
        ..Stub::default()
    }
    .command();
    std::fs::write(
        dir.path().join("Sando.toml"),
        format!("[app]\ncommand = {command:?}\n"),
    )
    .expect("writing Sando.toml");
    std::fs::create_dir(dir.path().join("site")).expect("creating the site");
    std::fs::write(dir.path().join("site/index.html"), "Home").expect("writing a page");
    dir
}

#[test]
fn the_app_is_stopped_with_sigint_once_the_crawl_is_done() {
    let site = signalled_site(&["SIGINT", "SIGTERM"], &[]);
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
    let site = signalled_site(&["SIGTERM"], &["SIGINT"]);
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    assert_eq!(read(&site.path().join("signal")), "SIGTERM");
}

#[test]
fn the_page_for_what_is_not_there_is_written_where_hosts_look_for_it() {
    let files = [
        ("index.html", "Home"),
        ("404.html", r#"<img src="/lost.png">"#),
        ("lost.png", "lost"),
    ];
    let config = "[prerender]\nnot_found = \"/nothing/here\"\n";
    let site = static_site(config, &files);
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    let dist = site.path().join("dist");
    assert_eq!(
        read(&dist.join("nothing/404.html")),
        files[1].1,
        "beside what was asked for, so a locale can have its own"
    );
    assert!(dist.join("lost.png").is_file(), "its links are followed");

    let site = static_site("[prerender]\nnot_found = \"/index.html\"\n", &files);
    let output = sdo_build(site.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "a page that is there is not it");
    assert!(
        stderr.contains("/index.html (200 OK), which has to answer 404"),
        "{stderr}"
    );
}

#[test]
fn the_headers_the_app_answers_with_are_written_for_the_host() {
    let files = [
        ("index.html", r#"<a href="/about/">About</a>"#),
        ("about/index.html", "About"),
    ];
    let header = "X-Content-Type-Options: nosniff";
    let site = static_site_with(header, "[prerender]\nheaders = true\n", &files);
    let output = sdo_build(site.path());
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    assert_eq!(
        read(&site.path().join("dist/_headers")),
        "/*\n  x-content-type-options: nosniff\n"
    );

    let site = static_site_with(header, "", &files);
    assert!(sdo_build(site.path()).status.success());
    assert!(
        !site.path().join("dist/_headers").exists(),
        "a host that does not read it would serve it"
    );
}

/// Kills the program when the test ends, however it ends.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// What the program at `addr` answers `path` with, once it listens.
fn get(addr: &str, path: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut stream = loop {
        match TcpStream::connect(addr) {
            Ok(stream) => break stream,
            Err(error) if Instant::now() > deadline => panic!("connecting to {addr}: {error}"),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .expect("sending a request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("reading the response");
    response
}

#[test]
fn a_binary_runs_with_its_assets_inside_and_nothing_beside_it() {
    let _held = EXAMPLE.lock().unwrap_or_else(PoisonError::into_inner);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/axum");
    let output = sdo_build_as(&example, &["--as", "binary"]);
    assert!(
        output.status.success(),
        "sdo build succeeds: {}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("Built dist/axum-example (")
            && stdout.contains("with 3 assets and 3 pages inside"),
        "{stdout}"
    );

    // Moved, so that nothing it reads can be found from where it was.
    let elsewhere = tempfile::tempdir().expect("a temporary directory");
    let binary = elsewhere.path().join("site");
    std::fs::rename(example.join("dist/axum-example"), &binary)
        .or_else(|_| std::fs::copy(example.join("dist/axum-example"), &binary).map(drop))
        .expect("moving the binary");
    let addr = free_addr().to_string();
    let _running = Guard(
        Command::new(&binary)
            .current_dir(elsewhere.path())
            .env_clear()
            .env("SANDO_ADDR", &addr)
            .spawn()
            .expect("starting the binary"),
    );

    // The app says of each page it draws that it can be drawn ahead. What was is
    // answered without that.
    let page = get(&addr, "/");
    assert!(page.contains("content-type: text/html"), "{page}");
    assert!(!page.contains("sando-prerender"), "{page}");
    assert!(get(&addr, "/de-DE/").contains("Deutsch"));
    let drawn_now = get(&addr, "/?drawn=now");
    assert!(drawn_now.contains("sando-prerender: true"), "{drawn_now}");
    let stylesheet = attribute(&page, "href", "/style.");
    let css = get(&addr, stylesheet);
    assert!(css.starts_with("HTTP/1.1 200 OK"), "{css}");
    assert!(css.contains("content-type: text/css"), "{css}");
    assert!(css.contains("immutable"), "{css}");
    assert!(css.contains("url(/mark."), "{css}");
}

#[test]
fn a_binary_is_for_an_app_that_cargo_builds() {
    let site = static_site("", &[("index.html", "Home")]);
    let output = sdo_build_as(site.path(), &["--as", "binary"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "there is nothing to compile");
    assert!(stderr.contains("app.package"), "{stderr}");
}

#[test]
fn the_sites_package_is_built_whichever_its_workspace_builds_by_default() {
    let site = tempfile::tempdir().expect("a temporary directory");
    for (path, text) in [
        ("Sando.toml", "[app]\npackage = \"site\"\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"site\"\n[workspace]\nmembers = [\"tool\"]\ndefault-members = [\"tool\"]\n",
        ),
        ("src/main.rs", "fn main() {}\n"),
        ("tool/Cargo.toml", "[package]\nname = \"tool\"\n"),
        ("tool/src/main.rs", "fn main() {}\n"),
    ] {
        let path = site.path().join(path);
        std::fs::create_dir_all(path.parent().expect("its directory")).expect("creating it");
        std::fs::write(path, text).expect("writing the site");
    }
    let output = sdo_build_as(site.path(), &["--as", "binary"]);
    assert!(output.status.success(), "{}", output.status);
    assert!(site.path().join("dist/site").is_file());
}

#[test]
fn a_site_over_an_api_serves_what_was_drawn_ahead_without_it() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/graphql");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e");
    let built = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--package", "graphql-example-api"])
        .current_dir(&examples)
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .expect("running cargo");
    assert!(built.success(), "the pretend API compiles");
    let api = Command::new(target.join("debug/graphql-example-api"))
        .spawn()
        .expect("starting the API");
    let api = Guard(api);
    // It answers no GET, and is there once it says so.
    get("127.0.0.1:4000", "/graphql");
    let output = sdo_build(&examples);
    assert!(output.status.success(), "sdo build: {}", output.status);
    drop(api);

    let addr = free_addr().to_string();
    let _running = Guard(
        Command::new(examples.join("dist/graphql-example"))
            .env_clear()
            .env("SANDO_ADDR", &addr)
            .spawn()
            .expect("starting the binary"),
    );
    let home = get(&addr, "/");
    assert!(home.starts_with("HTTP/1.1 200 OK"), "{home}");
    assert!(home.contains("askamastar-page: "), "{home}");
    let book = get(&addr, attribute(&home, "href", "/books/"));
    assert!(book.starts_with("HTTP/1.1 200 OK"), "{book}");
    let none = get(&addr, "/books/none");
    assert!(none.starts_with("HTTP/1.1 503"), "{none}");
}
