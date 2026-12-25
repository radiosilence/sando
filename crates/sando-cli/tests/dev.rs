//! `sdo dev` end to end, on a copy of the example site: pages carry the
//! client; a literal template edit shows before the rebuild; a compile error
//! is reported while the previous app serves on; an asset is republished
//! without a restart; a file the app is not compiled from restarts it; a
//! document that is not HTML is framed; and Datastar's requests are left as
//! they are. On a site that `sdo new` writes: a file among its routes is a page
//! as soon as it is there, at the address of its name. And on an app `sdo` does
//! not build, the stand-in in `stub`: a literal edit to a template is patched in
//! all the same, and the app is restarted.
//!
//! The copy is a package of its own, depending on sando by path and starting
//! from the workspace's lockfile so it resolves the same versions. It builds
//! into `target/e2e`, as the other end-to-end tests do, because the test's
//! own cargo holds the workspace's target directory.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod stub;

use stub::{Stub, free_addr};

/// A cold debug build of the example and its dependencies, on a slow runner.
const BUILD_TIMEOUT: Duration = Duration::from_secs(900);
/// A rebuild after an edit.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(180);

/// Stops sdo when the test ends, however it ends: SIGTERM, then SIGKILL.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        Command::new("kill")
            .args(["-TERM", &self.0.id().to_string()])
            .status()
            .ok();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// The example as a package of its own in a temporary directory.
fn site(workspace: &Path) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let example = workspace.join("examples/axum");
    for relative in [
        "Sando.toml",
        "build.rs",
        "src/main.rs",
        "templates/index.html",
        "assets/style.css",
        "assets/mark.svg",
        "assets/robots.txt",
        "locales/en-GB/messages.po",
        "locales/de-DE/messages.po",
        "locales/ar-EG/messages.po",
    ] {
        let target = dir.path().join(relative);
        std::fs::create_dir_all(target.parent().expect("a parent")).expect("creating a directory");
        std::fs::copy(example.join(relative), &target).expect("copying the example");
    }
    std::fs::copy(workspace.join("Cargo.lock"), dir.path().join("Cargo.lock"))
        .expect("copying the lockfile");
    // A step that owns the files it reads, as Tailwind owns its stylesheet.
    std::fs::create_dir_all(dir.path().join("styles")).expect("creating styles/");
    std::fs::write(dir.path().join("styles/extra.css"), "a { color: red; }\n")
        .expect("writing a step's input");
    let mut config = std::fs::read_to_string(dir.path().join("Sando.toml")).expect("Sando.toml");
    config.push_str(
        r#"
[[steps]]
name = "extra"
build = "cp styles/extra.css {assets}/extra.css"
dev = "cp styles/extra.css {assets}/extra.css"
on = ["styles/**"]
"#,
    );
    std::fs::write(dir.path().join("Sando.toml"), config).expect("adding a step");
    let sando = workspace.join("crates/sando");
    let sando = sando.to_str().expect("a UTF-8 path");
    std::fs::write(
        dir.path().join("Cargo.toml"),
        format!(
            r#"[package]
name = "axum-example"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
anyhow = "1"
askama = "0.16"
axum = {{ version = "0.8.9", default-features = false, features = ["http1", "tokio"] }}
sando = {{ path = {sando:?}, default-features = false, features = ["listener", "assets"] }}
tokio = {{ version = "1.54.1", features = ["macros", "rt-multi-thread", "signal"] }}

[build-dependencies]
sando = {{ path = {sando:?}, default-features = false, features = ["build"] }}
"#
        ),
    )
    .expect("writing Cargo.toml");
    dir
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// The status and body of a GET with `headers`.
fn get(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let mut request = agent().get(format!("http://{addr}{path}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut response = request.call().expect("requesting a page");
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .expect("reading the body");
    (status, body)
}

/// Every status `/_sando/events` sends, as JSON.
fn events(addr: SocketAddr) -> mpsc::Receiver<serde_json::Value> {
    let (send, receive) = mpsc::channel();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent
        .get(format!("http://{addr}/_sando/events"))
        .call()
        .expect("opening the event stream");
    std::thread::spawn(move || {
        let reader = BufReader::new(response.into_body().into_reader());
        for line in reader.lines().map_while(Result::ok) {
            if let Some(data) = line.strip_prefix("data:") {
                let status = serde_json::from_str(data.trim()).expect("a status is JSON");
                if send.send(status).is_err() {
                    return;
                }
            }
        }
    });
    receive
}

/// Waits for a status satisfying `want`.
fn status(
    events: &mpsc::Receiver<serde_json::Value>,
    timeout: Duration,
    what: &str,
    want: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(status) if want(&status) => return status,
            Ok(_) => continue,
            Err(_) => panic!("no status where {what} within {timeout:?}; sdo's output is above"),
        }
    }
}

/// Waits for lines of sdo's output containing each of `texts`, in any order.
fn lines(output: &mpsc::Receiver<String>, texts: &[&str], timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let mut missing: Vec<&str> = texts.to_vec();
    while !missing.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        match output.recv_timeout(left) {
            Ok(line) => missing.retain(|text| !line.contains(text)),
            Err(_) => {
                panic!("no lines containing {missing:?} within {timeout:?}; the output is above")
            }
        }
    }
}

/// Waits for a line of sdo's output containing `text`.
fn line(lines: &mpsc::Receiver<String>, text: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            Ok(line) if line.contains(text) => return line,
            Ok(_) => continue,
            Err(_) => panic!("no line containing {text:?} within {timeout:?}; the output is above"),
        }
    }
}

fn generation(status: &serde_json::Value) -> String {
    status["generation"]
        .as_str()
        .expect("a status names its generation")
        .to_owned()
}

/// The href of the page's stylesheet.
fn stylesheet(page: &str) -> String {
    let start = page
        .find("rel=\"stylesheet\" href=\"")
        .expect("a stylesheet link")
        + 23;
    page[start..start + page[start..].find('"').expect("the end of the href")].to_owned()
}

#[test]
fn dev_brings_each_kind_of_change_into_the_page() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = workspace.canonicalize().expect("the workspace");
    let dir = site(&workspace);
    let site = dir.path();
    let addr = free_addr();

    let mut sdo = Guard(
        Command::new(env!("CARGO_BIN_EXE_sdo"))
            .args(["dev", "--addr", &addr.to_string()])
            .current_dir(site)
            .env("CARGO_TARGET_DIR", workspace.join("target/e2e"))
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo"),
    );
    let stderr = sdo.0.stderr.take().expect("sdo's stderr");
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            send.send(line).ok();
        }
    });
    line(&lines, "Serving http", BUILD_TIMEOUT);

    let (code, page) = get(addr, "/", &[]);
    assert_eq!(code, 200, "{page}");
    assert!(
        page.contains(r#"<script type="module" src="/_sando/client.js"></script>"#),
        "the page carries the client: {page}"
    );
    let events = events(addr);
    let first = status(&events, CHANGE_TIMEOUT, "it says hello", |_| true);
    assert!(first["failure"].is_null(), "nothing has failed: {first}");

    // A literal edit: shown before the rebuild, then by the rebuilt app.
    let template = site.join("templates/index.html");
    let original = std::fs::read_to_string(&template).expect("reading the template");
    let edited = original.replace("<nav>", r#"<nav class="edited">"#);
    assert_ne!(edited, original, "the template has a <nav> to edit");
    std::fs::write(&template, &edited).expect("editing the template");
    line(&lines, "literal edit", CHANGE_TIMEOUT);
    let (_, page) = get(addr, "/", &[]);
    assert!(
        page.contains(r#"<nav class="edited">"#),
        "the edit shows before the rebuild: {page}"
    );
    line(&lines, "Rebuilt in", CHANGE_TIMEOUT);
    let (_, page) = get(addr, "/de-DE/", &[]);
    assert!(
        page.contains(r#"<nav class="edited">"#),
        "the rebuilt app renders the edit itself: {page}"
    );

    // A compile error: reported, while the last good app serves on.
    let broken = edited.replace("{{ locale.name }}</h1>", "{{ no_such_field }}</h1>");
    std::fs::write(&template, broken).expect("breaking the template");
    let failed = status(&events, CHANGE_TIMEOUT, "a failure stands", |s| {
        !s["failure"].is_null()
    });
    let detail = failed["failure"]["detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("no_such_field"),
        "the compiler's error reaches the page: {failed}"
    );
    let (code, page) = get(addr, "/", &[]);
    assert_eq!(code, 200, "the last good app still serves: {page}");

    std::fs::write(&template, &edited).expect("fixing the template");
    let fixed = status(&events, CHANGE_TIMEOUT, "the failure is over", |s| {
        s["failure"].is_null() && !s["building"].as_bool().unwrap_or(true)
    });
    assert_ne!(generation(&fixed), generation(&first));

    // An asset: republished under a new name, with no restart.
    let (_, page) = get(addr, "/", &[]);
    let before = stylesheet(&page);
    let css = site.join("assets/style.css");
    let mut text = std::fs::read_to_string(&css).expect("reading the stylesheet");
    text.push_str("\nnav { color: rebeccapurple; }\n");
    std::fs::write(&css, text).expect("editing the stylesheet");
    line(&lines, "Published changed assets", CHANGE_TIMEOUT);
    let (_, page) = get(addr, "/", &[]);
    assert_ne!(
        stylesheet(&page),
        before,
        "the page links the new stylesheet"
    );

    // A file the app is not compiled from, as content read at startup is.
    std::fs::write(site.join("notes.md"), "# Notes\n").expect("writing a content file");
    line(&lines, "Restarted in", CHANGE_TIMEOUT);

    // A step's own input runs the step and republishes, and leaves the app.
    std::fs::write(site.join("styles/extra.css"), "a { color: blue; }\n")
        .expect("editing a step's input");
    self::lines(
        &lines,
        &[
            "Running extra",
            "Published changed assets",
            "Kept the app running",
        ],
        CHANGE_TIMEOUT,
    );

    // Sando.toml is read again.
    let mut config = std::fs::read_to_string(site.join("Sando.toml")).expect("Sando.toml");
    config.push_str("\n# edited\n");
    std::fs::write(site.join("Sando.toml"), config).expect("editing Sando.toml");
    line(&lines, "Reloaded Sando.toml", CHANGE_TIMEOUT);

    // The staging directory is still watched after it is restaged.
    std::fs::write(site.join("styles/extra.css"), "a { color: green; }\n")
        .expect("editing a step's input again");
    line(&lines, "Published changed assets", CHANGE_TIMEOUT);

    // A document that is not HTML, opened in a tab, is framed.
    let (code, page) = get(addr, "/robots.txt", &[("sec-fetch-dest", "document")]);
    assert_eq!(code, 200);
    assert!(
        page.contains(r#"<iframe id="sando-frame" src="/_sando/raw/robots.txt">"#),
        "{page}"
    );
    let (code, raw) = get(addr, "/_sando/raw/robots.txt", &[]);
    assert_eq!(code, 200);
    assert!(raw.contains("User-agent"), "{raw}");
    let (_, plain) = get(addr, "/robots.txt", &[]);
    assert!(
        plain.contains("User-agent"),
        "a fetch gets the file itself: {plain}"
    );

    // A Datastar request gets the app's response as it is.
    let (_, page) = get(addr, "/", &[("datastar-request", "true")]);
    assert!(!page.contains("/_sando/client.js"), "{page}");

    // The package is still found once its version is another, as a release
    // pulled in has it.
    let manifest = site.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("reading Cargo.toml");
    let bumped = text.replace("version = \"0.0.0\"", "version = \"0.0.1\"");
    assert_ne!(bumped, text, "the manifest has a version to change");
    std::fs::write(&manifest, bumped).expect("editing Cargo.toml");
    line(&lines, "Changed Cargo.toml", CHANGE_TIMEOUT);
    // cargo writes the version to Cargo.lock as it builds, which has it build
    // once more, with nothing left to compile.
    line(&lines, "Restarted in", CHANGE_TIMEOUT);

    Command::new("kill")
        .args(["-TERM", &sdo.0.id().to_string()])
        .status()
        .expect("signalling sdo");
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = sdo.0.try_wait().expect("checking on sdo") {
            break status;
        }
        assert!(Instant::now() < deadline, "sdo did not stop on SIGTERM");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "stopping on SIGTERM is success: {status}");
}

/// An askamastar site as `sdo new` writes it, on this checkout's sando.
fn written(workspace: &Path) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let made = Command::new(env!("CARGO_BIN_EXE_sdo"))
        .args(["new", ".", "--template", "askamastar", "--deploy", "binary"])
        .args(["--name", "list", "--no-git"])
        .current_dir(dir.path())
        .status()
        .expect("running sdo new");
    assert!(made.success(), "sdo new writes a site");
    std::fs::copy(workspace.join("Cargo.lock"), dir.path().join("Cargo.lock"))
        .expect("copying the lockfile");
    std::fs::create_dir(dir.path().join(".cargo")).expect("creating .cargo/");
    let sando = workspace.join("crates/sando");
    std::fs::write(
        dir.path().join(".cargo/config.toml"),
        format!("[patch.crates-io]\nsando = {{ path = {sando:?} }}\n"),
    )
    .expect("naming this checkout");
    dir
}

#[test]
fn dev_has_a_page_for_each_file_of_the_routes() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = workspace.canonicalize().expect("the workspace");
    let dir = written(&workspace);
    let routes = dir.path().join("src/routes");
    let addr = free_addr();
    let mut sdo = Guard(
        Command::new(env!("CARGO_BIN_EXE_sdo"))
            .args(["dev", "--addr", &addr.to_string()])
            .current_dir(dir.path())
            .env("CARGO_TARGET_DIR", workspace.join("target/e2e"))
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo"),
    );
    let stderr = sdo.0.stderr.take().expect("sdo's stderr");
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            send.send(line).ok();
        }
    });
    line(&lines, "Serving http", BUILD_TIMEOUT);
    let events = events(addr);
    let nth = |status: &serde_json::Value| -> usize {
        let generation = generation(status);
        let nth = generation.rsplit('.').next().expect("it ends in a number");
        nth.parse().expect("a number")
    };
    let mut count = nth(&status(&events, CHANGE_TIMEOUT, "it says hello", |_| true));
    let mut built = |what: &str| {
        count += 1;
        let done = status(&events, CHANGE_TIMEOUT, what, |status| {
            nth(status) >= count && !status["building"].as_bool().unwrap_or(true)
        });
        assert!(done["failure"].is_null(), "{what}: {done}");
        // What `sdo` wrote for it is no change to build again for.
        assert_eq!(nth(&done), count, "{what}");
    };
    let code = |path: &str| get(addr, path, &[]).0;

    // An empty file is a page in the site's layout, with a template.
    std::fs::write(routes.join("about.rs"), "").expect("making a page");
    built("there is a page");
    let (_, page) = get(addr, "/about", &[]);
    assert!(page.contains("<h1>/about</h1>"), "{page}");
    assert!(page.contains("rel=\"canonical\""), "in the layout: {page}");

    // One with a parameter, under whose address another page has its forms.
    std::fs::create_dir(routes.join("items")).expect("making a folder");
    std::fs::write(routes.join("items/$id.rs"), "").expect("making a page");
    built("there is a page with a parameter");
    assert_eq!(code("/items/7"), 200);

    // Moved, a page has the address of its new name.
    std::fs::rename(routes.join("about.rs"), routes.join("who.rs")).expect("moving a page");
    built("the page has moved");
    assert_eq!((code("/who"), code("/about")), (200, 404));

    // Two files for one address: said, while the last good app serves on.
    let twice = routes.join("items.$id.rs");
    std::fs::copy(routes.join("items/$id.rs"), &twice).expect("copying a page");
    let failed = status(&events, CHANGE_TIMEOUT, "a failure stands", |status| {
        !status["failure"].is_null()
    });
    let detail = failed["failure"]["detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("`items.$id.rs` is named for `/items/{id}` too"),
        "{failed}"
    );
    assert_eq!(code("/items/7"), 200);
    std::fs::remove_file(twice).expect("removing the copy");
    built("the copy is gone");

    std::fs::remove_dir_all(routes.join("items")).expect("removing a page");
    built("the page is gone");
    assert_eq!((code("/items/7"), code("/")), (404, 200));
}

#[test]
fn dev_patches_and_restarts_an_app_it_does_not_build() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let site = dir.path();
    let command = Stub {
        dir: "templates",
        ..Stub::default()
    }
    .command();
    std::fs::write(
        site.join("Sando.toml"),
        format!("[app]\ncommand = {command:?}\n"),
    )
    .expect("writing Sando.toml");
    // Served as it is written, which is enough: what matters is that its
    // literal text reaches the page unchanged, as Jinja and Go copy it.
    std::fs::create_dir(site.join("templates")).expect("creating templates/");
    let template = site.join("templates/index.html");
    let original = r#"<!doctype html>
<html>
  <head><title>{{ title }}</title></head>
  <body>
    <p>Hello from a template</p>
    {% for item in items %}<li>{{ item }}</li>{% endfor %}
  </body>
</html>
"#;
    std::fs::write(&template, original).expect("writing the template");
    let addr = free_addr();

    let mut sdo = Guard(
        Command::new(env!("CARGO_BIN_EXE_sdo"))
            .args(["dev", "--addr", &addr.to_string()])
            .current_dir(site)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("starting sdo"),
    );
    let stderr = sdo.0.stderr.take().expect("sdo's stderr");
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("{line}");
            send.send(line).ok();
        }
    });
    line(&lines, "Serving http://", CHANGE_TIMEOUT);

    let edited = original.replace("Hello from a template", "Hello from an edited template");
    std::fs::write(&template, edited).expect("editing the template");
    line(&lines, "literal edit", CHANGE_TIMEOUT);
    line(&lines, "Rebuilt in", CHANGE_TIMEOUT);
    let (_, page) = get(addr, "/", &[]);
    assert!(
        page.contains("Hello from an edited template"),
        "the restarted app serves the edit: {page}"
    );
}

/// `sdo dev` on an app that cannot run beside itself.
struct Alone {
    sdo: Guard,
    lines: mpsc::Receiver<String>,
    addr: SocketAddr,
    dir: tempfile::TempDir,
}

impl Alone {
    /// Starts it, and returns once it serves.
    fn start(command: &str) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(
            dir.path().join("Sando.toml"),
            format!("[app]\ncommand = {command:?}\n\n[dev]\noverlap = false\n"),
        )
        .expect("writing Sando.toml");
        std::fs::create_dir(dir.path().join("pages")).expect("creating pages/");
        let addr = free_addr();
        edit(dir.path(), "before");
        std::fs::write(dir.path().join("starts"), "yes").expect("writing what lets it start");
        let mut sdo = Guard(
            Command::new(env!("CARGO_BIN_EXE_sdo"))
                .args(["dev", "--addr", &addr.to_string()])
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .expect("starting sdo"),
        );
        let stderr = sdo.0.stderr.take().expect("sdo's stderr");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("{line}");
                send.send(line).ok();
            }
        });
        line(&lines, "Serving http://", CHANGE_TIMEOUT);
        Self {
            sdo,
            lines,
            addr,
            dir,
        }
    }

    fn page(&self) -> String {
        let (code, page) = get(self.addr, "/", &[]);
        assert_eq!(code, 200, "{page}");
        page
    }
}

fn edit(site: &Path, text: &str) {
    let page = format!("<!doctype html><p>{text}</p>");
    std::fs::write(site.join("pages/index.html"), page).expect("writing the page");
}

#[test]
fn dev_stops_an_app_that_cannot_run_beside_itself_before_starting_the_next() {
    let app = Alone::start(
        &Stub {
            dir: "pages",
            hold: Some(free_addr()),
            ..Stub::default()
        }
        .command(),
    );
    // Whoever asks while neither is running is answered by the next.
    let (stop, stopped) = mpsc::channel::<()>();
    let addr = app.addr;
    let asking = std::thread::spawn(move || {
        let mut codes = Vec::new();
        while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) {
            codes.push(get(addr, "/", &[]).0);
            // Each request takes a port, and the system has only so many.
            std::thread::sleep(Duration::from_millis(5));
        }
        codes
    });
    edit(app.dir.path(), "after");
    line(&app.lines, "Rebuilt in", CHANGE_TIMEOUT);
    stop.send(()).expect("the asking thread");
    let codes = asking.join().expect("every request is answered");
    assert!(codes.iter().all(|code| *code == 200), "{codes:?}");
    assert!(app.page().contains("<p>after</p>"));
}

#[test]
fn dev_waits_for_what_a_crashed_app_left_before_starting_the_next() {
    // Something it started holds what only one can, and takes a second to go.
    // Outside the site, where a change would have the app started again.
    let held = tempfile::tempdir().expect("a temporary directory");
    let (lock, pid) = (held.path().join("lock"), held.path().join("pid"));
    let (lock, shown) = (lock.display(), pid.display());
    let left = format!(
        "(trap 'sleep 1; rmdir {lock}; exit' TERM; trap '' INT; while :; do sleep 0.1; done) &"
    );
    let app = Stub {
        dir: "pages",
        ..Stub::default()
    };
    let app = Alone::start(&format!(
        "mkdir {lock} || exit 1; {left} echo $$ > {shown}; {}",
        app.command()
    ));
    let pid = std::fs::read_to_string(&pid).expect("its pid");
    let killed = Command::new("kill").args(["-9", pid.trim()]).status();
    assert!(killed.expect("running kill").success());
    line(&app.lines, "The app exited", CHANGE_TIMEOUT);
    edit(app.dir.path(), "after");
    line(&app.lines, "Serving http://", CHANGE_TIMEOUT);
    assert!(app.page().contains("<p>after</p>"));
}

#[test]
fn dev_closes_the_event_streams_an_app_waits_for_as_it_stops() {
    let app = Alone::start(
        &Stub {
            dir: "pages",
            hold: Some(free_addr()),
            drain: true,
            ..Stub::default()
        }
        .command(),
    );
    let mut stream = std::net::TcpStream::connect(app.addr).expect("connecting");
    write!(stream, "GET /events HTTP/1.1\r\nHost: {}\r\n\r\n", app.addr).expect("asking");
    let mut events = BufReader::new(stream).lines();
    assert!(events.any(|line| line.is_ok_and(|line| line == "data: here")));

    let began = Instant::now();
    edit(app.dir.path(), "after");
    line(&app.lines, "Rebuilt in", CHANGE_TIMEOUT);
    // It would be told again after five seconds, and killed after ten.
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(app.page().contains("<p>after</p>"));
}

#[test]
fn dev_waits_for_all_that_an_app_started_before_starting_the_next() {
    let server = Stub {
        dir: "pages",
        hold: Some(free_addr()),
        drain: true,
        ..Stub::default()
    }
    .command();
    // The launcher is gone at once, and its server is still stopping.
    let app = Alone::start(&format!("trap 'exit 0' INT; ({server}) & wait"));
    edit(app.dir.path(), "after");
    line(&app.lines, "Rebuilt in", CHANGE_TIMEOUT);
    assert!(app.page().contains("<p>after</p>"));
}

#[test]
fn dev_leaves_nothing_running_when_it_ends_during_a_swap() {
    let hold = free_addr();
    let mut app = Alone::start(
        &Stub {
            dir: "pages",
            hold: Some(hold),
            drain: true,
            ..Stub::default()
        }
        .command(),
    );
    edit(app.dir.path(), "after");
    line(&app.lines, "Changed", CHANGE_TIMEOUT);
    // The old one is by now taking its time to stop.
    std::thread::sleep(stub::LINGER / 3);
    Command::new("kill")
        .args(["-INT", &app.sdo.0.id().to_string()])
        .status()
        .expect("stopping sdo");
    app.sdo.0.wait().expect("sdo ends");
    TcpListener::bind(hold).expect("nothing holds the address any more");
}

#[test]
fn dev_builds_a_fix_without_waiting_for_an_app_that_never_answers() {
    let server = Stub {
        dir: "pages",
        ..Stub::default()
    }
    .command();
    let app = Alone::start(&format!("grep -q yes starts || exec sleep 120; {server}"));
    let starts = app.dir.path().join("starts");
    std::fs::write(&starts, "no").expect("breaking the start");
    line(&app.lines, "Changed", CHANGE_TIMEOUT);
    std::thread::sleep(Duration::from_secs(1));

    let began = Instant::now();
    std::fs::write(&starts, "yes").expect("fixing the start");
    // Asked while nothing serves, so answered by the next that does.
    std::thread::sleep(Duration::from_millis(500));
    assert!(app.page().contains("<p>before</p>"));
    let took = began.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
}

#[test]
fn dev_refuses_a_second_session_on_the_same_site() {
    let server = Stub {
        dir: "pages",
        ..Stub::default()
    }
    .command();
    let first = Alone::start(&server);
    let second = Command::new(env!("CARGO_BIN_EXE_sdo"))
        .args(["dev", "--addr", &free_addr().to_string()])
        .current_dir(first.dir.path())
        .stdin(Stdio::null())
        .output()
        .expect("running sdo");
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(!second.status.success(), "{said}");
    assert!(
        said.contains(&format!(
            "already running for this site, on http://{}",
            first.addr
        )),
        "the error says where the first one is: {said}"
    );
    assert!(first.page().contains("<p>before</p>"));
}
