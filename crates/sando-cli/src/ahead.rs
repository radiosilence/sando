//! `[prerender].enabled`: the pages of a binary or a Worker that are the same
//! for everyone until the next build, drawn as it is built.
//!
//! The app is run and crawled as it is for `pages`, and each page is asked for
//! with the header `sando-prerender: true`. An app answers with `true` in the
//! same header, or with why the page is not one of these. A page that says
//! nothing is left to the app, and so is one whose other headers say that it is
//! not for everyone, since what is wrong here is served to everybody.
//!
//! What the app does not answer 200 is not drawn ahead either, but that fails
//! the build only if the app failed: a site that draws its pages on request
//! may well link what has to be signed in for.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::path::Path;

use anyhow::{Context as _, bail, ensure};
use memchr::memmem;
use sando::config::Project;
use sando::manifest::{self, Manifest, PRERENDER, Page, Pages};
use ureq::http::{HeaderMap, header};

use crate::crawl::{self, Kind};
use crate::status::{plural, say};

const UNSERVED: &str = "the program does not carry its prerendered pages: its build script has to call sando::build::configure(), and the app to have the layer sando::prerendered(PRERENDERED)";

/// Headers that belong to one answer, or to the connection it came by. What
/// serves the page writes its own.
const NOT_THE_PAGES: &[&str] = &[
    "connection",
    "content-length",
    "date",
    "keep-alive",
    PRERENDER,
    "transfer-encoding",
];

/// What may tell answers at one address apart here, since none of it is who
/// asks: how the answer is sent, which is up to what serves it, and whether
/// Datastar asked. A layer says the second of every answer there is, so it is
/// the app that knows, and a page is `true` only if Datastar is given the same.
const VARIES_HARMLESSLY: &[&str] = &["accept-encoding", "datastar-request", PRERENDER];

/// A page as the app drew it.
pub struct Ahead {
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Asks the app at `addr` for every page that is linked, and returns those to
/// draw ahead, in the order of their paths. Says which are not and why.
pub fn pages(addr: SocketAddr, project: &Project, assets: &Manifest) -> anyhow::Result<Vec<Ahead>> {
    say("Crawling", format_args!("http://{addr}"));
    let origin = project.config.site.origin.as_deref();
    let skip = &project.config.prerender.skip;
    let agent = crawl::agent();
    let assets: BTreeSet<_> = assets.values().map(|file| format!("/{file}")).collect();

    let starts = std::iter::once("/").chain(project.entries.iter().map(String::as_str));
    // The start may be an entry too, as the home of the first locale is.
    let mut found: BTreeSet<_> = starts.map(str::to_owned).collect();
    let mut queue: VecDeque<_> = found.iter().cloned().collect();
    let mut ahead = Vec::new();
    let mut left = BTreeMap::new();
    let mut failed = Vec::new();
    while let Some(path) = queue.pop_front() {
        let mut response = agent
            .get(crawl::url(addr, &path))
            .header(PRERENDER, "true")
            .call()
            .with_context(|| format!("fetching {path}"))?;
        let status = response.status();
        let kind = Kind::of(text(response.headers(), header::CONTENT_TYPE.as_str()));
        let body = crawl::body(&mut response).with_context(|| format!("reading {path}"))?;

        let to = text(response.headers(), header::LOCATION.as_str());
        let links = match kind {
            _ if status.is_redirection() => vec![to.to_owned()],
            Kind::Page => crawl::links(kind, &String::from_utf8_lossy(&body)),
            _ => Vec::new(),
        };
        for link in links {
            // Its trailing slash is part of an address here: the app decides
            // whether it answers both, and a page is served at the one it has.
            if let Some(target) = crawl::internal(&link, &path, origin)
                && !skip
                    .iter()
                    .any(|prefix| target.starts_with(prefix.as_str()))
                && !assets.contains(&target)
                && found.insert(target.clone())
            {
                queue.push_back(target);
            }
        }

        if status.is_server_error() {
            failed.push(format!("{path} ({status})"));
        } else if status.is_redirection() {
            left.insert(path, format!("it leads to {to}"));
        } else if !status.is_success() {
            left.insert(path, format!("it answered {status}"));
        } else if kind == Kind::Page {
            match own(response.headers()) {
                Some(why) => {
                    left.insert(path, why);
                }
                None => ahead.push(Ahead {
                    headers: kept(response.headers()),
                    path,
                    body,
                }),
            }
        }
    }
    if !failed.is_empty() {
        bail!(
            "pages that the app failed to draw:\n  {}",
            failed.join("\n  ")
        );
    }
    for (path, why) in left {
        say("On request", format_args!("{path}: {why}"));
    }
    ahead.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(ahead)
}

/// Writes the pages where a build script finds them, by `sando::build`.
pub fn stage(pages: &[Ahead], dir: &Path) -> anyhow::Result<()> {
    crate::build::clear(dir)?;
    let mut listed = Pages::new();
    for (number, page) in pages.iter().enumerate() {
        // An address can hold what a file's name cannot.
        let file = format!("{number}.html");
        crate::build::write(&dir.join(&file), &page.body)?;
        let headers = page.headers.clone();
        listed.insert(page.path.clone(), Page { file, headers });
    }
    let listed = serde_json::to_vec_pretty(&listed).context("listing the pages")?;
    crate::build::write(&dir.join(manifest::PAGES), &listed)
}

/// Fails if the program at `path` does not have the pages, which is known by
/// the first: nothing refers to them in an app without the layer, and they are
/// then left out as it is linked.
pub fn check_carried(path: &Path, pages: &[Ahead]) -> anyhow::Result<()> {
    let Some(page) = pages.iter().find(|page| !page.body.is_empty()) else {
        return Ok(());
    };
    let program = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    ensure!(memmem::find(&program, &page.body).is_some(), UNSERVED);
    Ok(())
}

/// The file that Cloudflare serves at exactly `path`: `/about` is
/// `about.html`, and `/about/` is `about/index.html`.
pub fn file(path: &str) -> String {
    if path.ends_with('/') {
        format!("{path}index.html")
    } else if crawl::names_html(path) {
        path.to_owned()
    } else {
        format!("{path}.html")
    }
}

/// How many there are, for the line that says what was built.
pub fn count(pages: &[Ahead]) -> String {
    plural(pages.len(), "page", "pages")
}

/// Why a page is the app's to draw, if it is.
fn own(headers: &HeaderMap) -> Option<String> {
    match text(headers, PRERENDER) {
        "true" => {}
        "" => return Some(format!("it does not say {PRERENDER}")),
        why => return Some(why.to_owned()),
    }
    if headers.contains_key(header::SET_COOKIE) {
        return Some("it sets a cookie".to_owned());
    }
    let is_said = |name, words: &[&str]| words_of(headers, name).any(|w| words.contains(&&*w));
    if is_said(header::CACHE_CONTROL, &["private", "no-store"]) {
        return Some("its cache-control says that it is not to be kept".to_owned());
    }
    let varies = words_of(headers, header::VARY).find(|by| !VARIES_HARMLESSLY.contains(&&**by));
    varies.map(|by| format!("it varies by {by}"))
}

/// The words of a header that is a list, whatever the case and the values.
fn words_of(headers: &HeaderMap, name: header::HeaderName) -> impl Iterator<Item = String> {
    let all = headers.get_all(name).iter();
    let all = all.map(|value| String::from_utf8_lossy(value.as_bytes()).to_ascii_lowercase());
    all.flat_map(|value| {
        let words = value.split(',').map(|word| {
            let word = word.split('=').next().unwrap_or_default();
            word.trim().to_owned()
        });
        words.collect::<Vec<_>>()
    })
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    let value = headers.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}

fn kept(headers: &HeaderMap) -> Vec<(String, String)> {
    let kept = headers
        .iter()
        .filter(|(name, _)| !NOT_THE_PAGES.contains(&name.as_str()));
    kept.filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;

    use ureq::http::{HeaderName, HeaderValue};

    use super::*;

    fn said(headers: &[(&'static str, &'static str)]) -> Option<String> {
        let headers = headers.iter().map(|&(name, value)| {
            let name = HeaderName::from_static(name);
            (name, HeaderValue::from_static(value))
        });
        own(&headers.collect())
    }

    #[test]
    fn a_page_is_drawn_ahead_only_if_nothing_says_that_it_is_somebodys() {
        const TRUE: (&str, &str) = (PRERENDER, "true");
        for harmless in [
            ("cache-control", "public, max-age=60"),
            ("cache-control", "no-cache"),
            ("vary", "Accept-Encoding"),
            ("vary", "datastar-request"),
            ("x-frame-options", "DENY"),
        ] {
            assert_eq!(said(&[TRUE, harmless]), None, "{harmless:?}");
        }
        for (header, why) in [
            (("set-cookie", "a=b"), "cookie"),
            (("cache-control", "max-age=0, Private"), "cache-control"),
            (("cache-control", "private=\"x\""), "cache-control"),
            (("cache-control", "no-store"), "cache-control"),
            (("vary", "accept-encoding, Cookie"), "varies by cookie"),
            (("vary", "*"), "varies by *"),
        ] {
            let said = said(&[TRUE, header]).expect("it is left to the app");
            assert!(said.contains(why), "{header:?}: {said}");
        }
        assert_eq!(
            said(&[(PRERENDER, "it posts")]).as_deref(),
            Some("it posts")
        );
        assert!(said(&[]).is_some());
    }

    /// An app that answers each path as listed, for as long as the test runs.
    fn app(answers: &'static [(&str, &str, &str)]) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let addr = listener.local_addr().expect("its address");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("a connection");
                let mut asked = BufReader::new(&stream);
                let mut first = String::new();
                asked.read_line(&mut first).expect("a request");
                let mut line = String::new();
                while asked.read_line(&mut line).expect("its headers") > 2 {
                    line.clear();
                }
                let path = first.split(' ').nth(1).expect("a path");
                let found = answers.iter().find(|(at, ..)| *at == path);
                let (_, head, body) = found.unwrap_or(&("", "404 Not Found", "nothing"));
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {head}\r\ncontent-type: text/html\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
                )
                .expect("answering");
            }
        });
        addr
    }

    fn crawled(answers: &'static [(&str, &str, &str)]) -> anyhow::Result<Vec<Ahead>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Sando.toml");
        std::fs::write(
            &file,
            "[app]\npackage = \"site\"\n[prerender]\nenabled = true\nentries = [\"/\", \"/about\"]\nskip = [\"/skipped\"]\n",
        )?;
        let assets = [("a.png".to_owned(), "a.1a2b3c4d.png".to_owned())];
        pages(
            app(answers),
            &Project::load(&file)?,
            &Manifest::from_iter(assets),
        )
    }

    #[test]
    fn what_can_be_drawn_ahead_is_and_the_rest_is_left_to_the_app() {
        let pages = crawled(&[
            (
                "/",
                "200 OK\r\nsando-prerender: true\r\nx-kept: yes",
                "<a href=/about><a href=/mine><a href=/moved><a href=/in><a href=/gone><a href=/skipped/a><img src=/a.1a2b3c4d.png>",
            ),
            ("/about", "200 OK\r\nsando-prerender: true", "about"),
            (
                "/mine",
                "200 OK\r\nsando-prerender: true\r\nset-cookie: a=b",
                "mine",
            ),
            ("/moved", "303 See Other\r\nlocation: /new", ""),
            ("/new", "200 OK\r\nsando-prerender: true", "new"),
            ("/in", "401 Unauthorized\r\nsando-prerender: true", "in"),
            ("/skipped/a", "500 Internal Server Error", ""),
            ("/a.1a2b3c4d.png", "500 Internal Server Error", ""),
        ])
        .expect("nothing that is asked for fails");
        let paths: Vec<_> = pages.iter().map(|page| &*page.path).collect();
        assert_eq!(paths, ["/", "/about", "/new"]);
        assert!(pages[0].headers.contains(&("x-kept".into(), "yes".into())));
        assert_eq!(pages[1].body, b"about");
    }

    #[test]
    fn a_page_that_the_app_fails_to_draw_fails_the_build() {
        let failed = crawled(&[
            ("/", "200 OK", "<a href=/broken>"),
            ("/broken", "503 Service Unavailable", ""),
        ]);
        let error = failed.err().expect("it fails").to_string();
        assert!(error.contains("/broken (503"), "{error}");
    }

    #[test]
    fn what_belongs_to_one_answer_is_not_kept() {
        let headers = [("date", "now"), (PRERENDER, "true"), ("x-kept", "yes")];
        let headers = headers.map(|(name, value)| {
            let name = HeaderName::from_static(name);
            (name, HeaderValue::from_static(value))
        });
        let kept = kept(&HeaderMap::from_iter(headers));
        assert_eq!(kept, [("x-kept".to_owned(), "yes".to_owned())]);
    }

    #[test]
    fn a_page_has_the_file_that_is_served_at_its_address() {
        for (path, is) in [
            ("/", "/index.html"),
            ("/about", "/about.html"),
            ("/fr/", "/fr/index.html"),
            ("/privacy.html", "/privacy.html"),
        ] {
            assert_eq!(file(path), is);
        }
    }
}
