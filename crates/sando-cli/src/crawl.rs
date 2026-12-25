//! `sdo build`'s crawl: the running app fetched over HTTP from `/` and every
//! `[prerender].entries` path, following links, with each response written
//! to `dist/`.
//!
//! Links are followed from HTML (`href`, `src`, `srcset`, `poster` and a
//! meta's `content`, which carries Open Graph URLs), stylesheets (`url()`
//! and `@import`) and JSON such as a web manifest (strings that are paths,
//! and relative `src` and `start_url` values). Only the app's own paths are
//! followed: a root path, a relative one, or an absolute URL on
//! `[site].origin`, which counts as its path.
//!
//! `/cv` and `/cv/` are one page written to one file, so a path is keyed
//! without its trailing slash and fetched as first found. An HTML response is
//! a page, written as `<path>/index.html`; anything else is written at its
//! path, as is a page whose path names an HTML file (`/privacy.html`).
//! Links are read only from tags, never from text or a script, so a code
//! sample showing markup is not followed. `[prerender].skip` names paths
//! that are not followed at all. Redirects are not followed: a static host would answer the path
//! with a page, not a redirect, so any status but 200 fails the build, after
//! the crawl has found every such path.
//!
//! The one page with another status is `[prerender].not_found`, which has to
//! answer 404 and is written as the `404.html` that static hosts look for.
//! `[prerender].headers` adds what the app answered with besides its bodies
//! (`headers`).
//!
//! The app is stopped with SIGINT once the crawl is done, not SIGTERM, which
//! a service following the standard answers by serving on while an ingress
//! drops it; `app::with_app` escalates to SIGTERM and SIGKILL.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use sando::config::Project;
use sando::pipeline::{css_references, json_references};
use ureq::http::StatusCode;

use crate::headers::{self, Headers};

/// What a link may hold that a request line may not, encoded on the way out.
/// `%` is not among them, so a link already encoded is sent as written.
const UNSAFE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'|')
    .add(b'\\')
    .add(b'^');

/// Generous for one page, since a slow page is the app's to fix, not a
/// reason to fail its build; short of hanging the build on one that never
/// answers.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Summary {
    pub pages: usize,
    pub files: usize,
}

/// What a response is, by its `Content-Type`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Page,
    Css,
    Json,
    Other,
}

impl Kind {
    pub fn of(content_type: &str) -> Self {
        let essence = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if essence == "text/html" {
            Self::Page
        } else if essence == "text/css" {
            Self::Css
        } else if essence.contains("json") {
            Self::Json
        } else {
            Self::Other
        }
    }
}

/// Crawls the app at `addr` into `dist`, which is empty.
pub fn crawl(addr: SocketAddr, project: &Project, dist: &Path) -> anyhow::Result<Summary> {
    let origin = project.config.site.origin.as_deref();
    let skip = &project.config.prerender.skip;

    let agent = agent();

    let mut queue = VecDeque::new();
    // Each path's key to what first linked it, for the failure's message.
    let mut found_in = BTreeMap::new();
    let not_found = project.not_found.iter();
    let entries = project.entries.iter();
    let starts = std::iter::once(("/", "the crawl's start"))
        .chain(not_found.map(|path| (path.as_str(), "[prerender].not_found")))
        .chain(entries.map(|path| (path.as_str(), "[prerender].entries")));
    for (path, from) in starts {
        if found_in.insert(key(path), from.to_owned()).is_none() {
            queue.push_back(path.to_owned());
        }
    }

    let mut headers = Headers::default();
    let mut written = BTreeSet::new();
    let mut pages = 0;
    let mut broken = Vec::new();
    while let Some(path) = queue.pop_front() {
        let mut response = agent
            .get(url(addr, &path))
            .call()
            .with_context(|| format!("fetching {path}"))?;
        let status = response.status();
        let is_not_found = project.not_found.contains(&path);
        let wanted = if is_not_found {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::OK
        };
        if status != wanted {
            let why = if is_not_found {
                "which has to answer 404 as [prerender].not_found".to_owned()
            } else {
                format!("linked from {}", found_in[&key(&path)])
            };
            broken.push(format!("{path} ({status}), {why}"));
            continue;
        }
        let kind = Kind::of(
            response
                .headers()
                .get(ureq::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default(),
        );
        let body = body(&mut response).with_context(|| format!("reading {path}"))?;

        let text = std::str::from_utf8(&body).unwrap_or_default();
        for link in links(kind, text) {
            if let Some(target) = internal(&link, &path, origin)
                && !skip
                    .iter()
                    .any(|prefix| target.starts_with(prefix.as_str()))
                && !found_in.contains_key(&key(&target))
            {
                found_in.insert(key(&target), path.clone());
                queue.push_back(target);
            }
        }

        // A host serves the page at whatever address is not there, so it is
        // written by the name hosts look for, and has no headers of its own.
        let address = if is_not_found {
            if kind != Kind::Page {
                bail!("{path} answered with something other than HTML, which 404.html cannot hold");
            }
            let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            format!("{dir}/404.html")
        } else {
            let key = key(&path);
            let address = if kind == Kind::Page && !names_html(&key) && key != "/" {
                format!("{key}/")
            } else {
                key.clone()
            };
            let sent = response.headers().iter();
            let sent: Vec<_> = sent
                .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?)))
                .collect();
            if let Some(bare) = without_html(&address) {
                headers.record(&bare, sent.iter().copied());
            }
            headers.record(&address, sent);
            key
        };
        let file = file_for(dist, &address, kind)?;
        if !written.insert(file.clone()) {
            bail!(
                "{path} would overwrite {}, written for another path",
                file.display()
            );
        }
        crate::build::write(&file, &body)?;
        if kind == Kind::Page {
            pages += 1;
        }
    }

    if !broken.is_empty() {
        bail!(
            "paths that did not answer as they should:\n  {}",
            broken.join("\n  ")
        );
    }
    if project.config.prerender.headers {
        crate::build::write(&dist.join(headers::FILE), headers.render("")?.as_bytes())?;
    }
    Ok(Summary {
        pages,
        files: written.len() - pages,
    })
}

/// What asks the app: it is told of every status, and follows nothing itself.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .user_agent(concat!("sdo/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{}", utf8_percent_encode(path, UNSAFE))
}

/// The whole body, however long.
pub fn body(response: &mut ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, ureq::Error> {
    let body = response.body_mut().with_config();
    body.limit(u64::MAX).read_to_vec()
}

/// The links in a response of `kind`, as written.
pub fn links(kind: Kind, text: &str) -> Vec<String> {
    match kind {
        Kind::Page => html_links(text),
        Kind::Css => css_references(text)
            .into_iter()
            .map(|r| text[r].to_owned())
            .collect(),
        Kind::Json => json_links(text),
        Kind::Other => Vec::new(),
    }
}

/// HTML attributes that hold a URL, or (`srcset`) a list of them.
const ATTRIBUTES: &[&str] = &["href", "src", "srcset", "poster", "content"];

/// The values of [`ATTRIBUTES`], quoted or not, with the character
/// references a URL can hold decoded. An attribute counts only after
/// whitespace, so `data-src` is not read as `src`, and `content` only when
/// its value is a root path or an absolute URL.
fn html_links(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tag in tags(html) {
        tag_links(tag, &mut out);
    }
    out
}

/// Each start tag's text, from its name to before its `>`, skipping
/// comments and the contents of `script` and `style`, which are not markup.
fn tags(html: &str) -> Vec<&str> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(offset) = html[at..].find('<') {
        let start = at + offset + 1;
        if html[start..].starts_with("!--") {
            at = html[start..]
                .find("-->")
                .map_or(html.len(), |end| start + end + 3);
            continue;
        }
        if !bytes.get(start).is_some_and(u8::is_ascii_alphabetic) {
            at = start;
            continue;
        }
        let mut quote = None;
        let mut end = html.len();
        for (i, &byte) in bytes.iter().enumerate().skip(start) {
            match (quote, byte) {
                (None, b'"' | b'\'') => quote = Some(byte),
                (Some(open), _) if byte == open => quote = None,
                (None, b'>') => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        let tag = &html[start..end];
        out.push(tag);
        at = (end + 1).min(html.len());
        let name: String = tag
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if matches!(name.as_str(), "script" | "style") {
            let close = format!("</{name}");
            at = find_ignoring_case(html, &close, at).unwrap_or(html.len());
        }
    }
    out
}

fn tag_links(html: &str, out: &mut Vec<String>) {
    let bytes = html.as_bytes();
    for name in ATTRIBUTES {
        let mut from = 0;
        while let Some(found) = find_ignoring_case(html, name, from) {
            from = found + name.len();
            if found == 0 || !bytes[found - 1].is_ascii_whitespace() {
                continue;
            }
            let Some(value) = attribute_value(html, from) else {
                continue;
            };
            let value = decode_references(value);
            if *name == "content" {
                // A meta's content is a link only when it says so: og:url and
                // og:image are absolute, and `width=device-width` is not a path.
                if value.starts_with('/') || value.contains("://") {
                    out.push(value);
                }
            } else if *name == "srcset" {
                out.extend(
                    value
                        .split(',')
                        .filter_map(|c| c.split_ascii_whitespace().next())
                        .map(str::to_owned),
                );
            } else {
                out.push(value);
            }
        }
    }
}

fn find_ignoring_case(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let needle = needle.as_bytes();
    (from..=bytes.len().checked_sub(needle.len())?)
        .find(|&i| bytes[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

/// The value of the attribute whose name ends at `at`: `= "…"`, `= '…'` or
/// unquoted. `None` when no `=` follows, as for a bare word in text.
fn attribute_value(html: &str, at: usize) -> Option<&str> {
    let rest = html[at..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    match rest.chars().next()? {
        quote @ ('"' | '\'') => {
            let inner = &rest[1..];
            inner.find(quote).map(|end| &inner[..end])
        }
        _ => {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(rest.len());
            Some(&rest[..end])
        }
    }
}

/// `&amp;` and the other references that turn up in a URL attribute.
fn decode_references(value: &str) -> String {
    if !value.contains('&') {
        return value.to_owned();
    }
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Strings in a JSON document that are links: any that starts with `/` or
/// `http`, and a `src` or `start_url` value, which a web manifest may write
/// relative to itself. Other strings are words (`standalone`), not paths.
fn json_links(json: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut key = None;
    for range in json_references(json) {
        let value = &json[range.clone()];
        let after = json.get(range.end + 1..).unwrap_or_default().trim_start();
        if after.starts_with(':') {
            key = Some(value);
            continue;
        }
        let before = json
            .get(..range.start.saturating_sub(1))
            .unwrap_or_default();
        let keyed = before.trim_end().ends_with(':');
        let relative = keyed && matches!(key, Some("src" | "start_url"));
        if value.starts_with('/') || value.starts_with("http") || relative {
            out.push(value.to_owned());
        }
    }
    out
}

/// The app's own path a link written in the response at `base` names, or
/// `None` for a link elsewhere: another host, another scheme, a fragment.
pub fn internal(link: &str, base: &str, origin: Option<&str>) -> Option<String> {
    let link = link.trim();
    let link = match origin.and_then(|o| link.strip_prefix(o)) {
        Some("") => "/",
        Some(rest) if rest.starts_with(['/', '?', '#']) => rest,
        Some(_) => return None,
        None => link,
    };
    if link.starts_with("//") || link.starts_with('#') || has_scheme(link) {
        return None;
    }
    let path = link.split(['?', '#']).next().unwrap_or(link);
    if path.is_empty() {
        return None;
    }
    let joined = if path.starts_with('/') {
        path.to_owned()
    } else {
        let dir = base.rsplit_once('/').map_or("", |(dir, _)| dir);
        format!("{dir}/{path}")
    };
    normalise(&joined)
}

fn has_scheme(link: &str) -> bool {
    let Some(colon) = link.find(':') else {
        return false;
    };
    let scheme = &link[..colon];
    scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `/a/./b/../c/` as `/a/c/`, keeping a trailing slash, or `None` when `..`
/// climbs above the root.
fn normalise(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.split('/').skip(1) {
        match part {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let trailing = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut out: String = parts
        .iter()
        .filter(|p| !p.is_empty())
        .flat_map(|p| ["/", p])
        .collect();
    if out.is_empty() || trailing {
        out.push('/');
    }
    Some(out)
}

/// A path without its trailing slash, the root aside: one key for `/cv` and
/// `/cv/`.
fn key(path: &str) -> String {
    match path.trim_end_matches('/') {
        "" => "/".to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

/// Where Cloudflare serves the file at `path`, if it takes `.html` off.
pub fn without_html(path: &str) -> Option<String> {
    match path.strip_suffix("/index.html") {
        Some(directory) => Some(format!("{directory}/")),
        None => path.strip_suffix(".html").map(str::to_owned),
    }
}

/// Whether a path names an HTML file, as `/privacy.html` does.
pub fn names_html(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

/// Where the response at `key` is written: a page as `index.html` in its
/// directory unless its path already names an HTML file, anything else at its
/// path, each segment percent-decoded as a static host decodes the request.
fn file_for(dist: &Path, key: &str, kind: Kind) -> anyhow::Result<PathBuf> {
    let mut file = dist.to_owned();
    for segment in key.split('/').filter(|s| !s.is_empty()) {
        let segment = percent_encoding::percent_decode_str(segment)
            .decode_utf8()
            .with_context(|| format!("{key} is not UTF-8 once decoded"))?;
        if matches!(segment.as_ref(), "." | "..") || segment.contains(['/', '\0']) {
            bail!("{key} cannot be written as a file");
        }
        file.push(segment.as_ref());
    }
    match kind {
        Kind::Page if names_html(key) => Ok(file),
        Kind::Page => Ok(file.join("index.html")),
        _ if key == "/" => {
            bail!("/ answered with something other than HTML, which dist/ cannot hold")
        }
        _ => Ok(file),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_names_its_file_has_the_address_it_is_served_at() {
        for (path, served) in [
            ("/privacy.html", Some("/privacy")),
            ("/legal/index.html", Some("/legal/")),
            ("/index.html", Some("/")),
            ("/about/", None),
        ] {
            assert_eq!(without_html(path).as_deref(), served, "{path}");
        }
    }

    #[test]
    fn html_links_are_read_from_url_attributes_quoted_or_not() {
        let html = r#"<a href="/a">x</a><img src='/b.png' srcset="/c.png 1x, /d.png 2x" data-src="/no">
<link rel=stylesheet href=/e.css><meta property="og:image" content="https://example.com/f.png">
<meta name="viewport" content="width=device-width, initial-scale=1">
<a HREF="/g?x=1&amp;y=2">href=/not-an-attribute</a> src is a word"#;
        assert_eq!(
            html_links(html),
            [
                "/a",
                "/b.png",
                "/c.png",
                "/d.png",
                "/e.css",
                "https://example.com/f.png",
                "/g?x=1&y=2"
            ]
        );
    }

    #[test]
    fn markup_shown_as_text_or_written_by_a_script_is_not_a_link() {
        let html = r#"<pre>&lt;a href=&#34;/shown&#34;&gt; href=/also-shown</pre>
<script>const a = "<a href='/scripted'>"; if (1 < 2) {}</script><!-- <a href="/commented"> -->
<a title="a > b" href="/real">x</a>"#;
        assert_eq!(html_links(html), ["/real"]);
    }

    #[test]
    fn a_manifest_links_its_paths_and_relative_sources_but_not_its_words() {
        let json = r#"{"start_url": "/", "display": "standalone", "icons": [{"src": "icon.png", "type": "image/png"}, {"src": "/big.png"}]}"#;
        assert_eq!(json_links(json), ["/", "icon.png", "/big.png"]);
    }

    #[test]
    fn internal_paths_include_the_origins_and_resolve_relative_links() {
        let origin = Some("https://example.com");
        let path = |link: &str, base: &str| internal(link, base, origin);
        assert_eq!(path("/a?x#y", "/").as_deref(), Some("/a"));
        assert_eq!(path("https://example.com", "/x").as_deref(), Some("/"));
        assert_eq!(
            path("https://example.com/de-DE/", "/").as_deref(),
            Some("/de-DE/")
        );
        assert_eq!(path("b.png", "/de-DE/").as_deref(), Some("/de-DE/b.png"));
        assert_eq!(path("b.png", "/de-DE").as_deref(), Some("/b.png"));
        assert_eq!(path("../b.png", "/css/site.css").as_deref(), Some("/b.png"));
        assert_eq!(path("./", "/de-DE/cv").as_deref(), Some("/de-DE/"));
        for outside in [
            "https://example.com.evil/",
            "https://other.example/",
            "//cdn.example/x.js",
            "mailto:me@example.com",
            "#top",
            "",
            "../../above",
        ] {
            assert_eq!(path(outside, "/a/b"), None, "{outside:?}");
        }
    }

    #[test]
    fn a_page_is_written_as_its_directory_index_and_a_file_at_its_path() {
        let dist = Path::new("/dist");
        let at = |key: &str, kind| file_for(dist, key, kind).expect("a file");
        assert_eq!(at("/", Kind::Page), Path::new("/dist/index.html"));
        assert_eq!(
            at("/de-DE", Kind::Page),
            Path::new("/dist/de-DE/index.html")
        );
        assert_eq!(
            at("/privacy.html", Kind::Page),
            Path::new("/dist/privacy.html")
        );
        assert_eq!(
            at("/robots.txt", Kind::Other),
            Path::new("/dist/robots.txt")
        );
        assert_eq!(
            at("/caf%C3%A9.txt", Kind::Other),
            Path::new("/dist/café.txt")
        );
        assert!(file_for(dist, "/", Kind::Other).is_err());
        assert!(file_for(dist, "/a%2F..%2Fb", Kind::Other).is_err());
    }

    #[test]
    fn a_response_is_classified_by_its_media_type() {
        assert!(Kind::of("text/html; charset=utf-8") == Kind::Page);
        assert!(Kind::of("TEXT/CSS") == Kind::Css);
        assert!(Kind::of("application/manifest+json") == Kind::Json);
        assert!(Kind::of("image/png") == Kind::Other);
    }
}
