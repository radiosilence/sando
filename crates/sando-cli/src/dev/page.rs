//! The HTML `sdo dev` writes: the tags it injects into the app's documents,
//! the page that shows a document which is not HTML, and its own status page
//! for when no app is running.

/// The injected script's path. Its tag is the same in every generation, so a
/// morph keeps it rather than running it again.
pub const CLIENT: &str = "/_sando/client.js";

/// Whether `body` is a whole HTML document rather than a fragment, which is
/// where the script goes: a fragment (a Datastar patch, an htmx swap) is
/// placed into a page that already has it.
pub fn is_document(body: &[u8]) -> bool {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    let start = body
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(body.len());
    let head: Vec<u8> = body[start..]
        .iter()
        .take(14)
        .map(u8::to_ascii_lowercase)
        .collect();
    head.starts_with(b"<!doctype html") || head.starts_with(b"<html")
}

/// The tags every page carries: the generation of the app that rendered it,
/// so a page served just before a switch catches up; a digest of the
/// scripts it was served with, so a change to them reloads the page; whether
/// a form's submission rendered it, so it is not fetched again by its URL;
/// and the client.
fn tags(generation: &str, scripts: u64, from_form: bool) -> String {
    let form = if from_form {
        r#"<meta name="sando-form" content="">"#
    } else {
        ""
    };
    format!(
        r#"<meta name="sando-generation" content="{generation}"><meta name="sando-scripts" content="{scripts:016x}">{form}<script type="module" src="{CLIENT}"></script>"#
    )
}

/// A digest of the scripts that run in `html`: each one's `src`, or its text
/// when inline, in order. It is taken from the HTML as served rather than
/// from the page as it stands, which other scripts may have added to, and
/// leaves out what changes on every render, such as a `nonce`.
pub fn scripts(html: &str) -> u64 {
    let lower = html.to_ascii_lowercase();
    let mut digest = std::hash::DefaultHasher::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find("<script") {
        let start = at + found + "<script".len();
        let Some(end) = lower[start..].find('>').map(|i| start + i) else {
            break;
        };
        if !lower[start..].starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/') {
            at = start;
            continue;
        }
        let attributes = attributes(&html[start..end]);
        let body_start = end + 1;
        let body_end = lower[body_start..]
            .find("</script")
            .map_or(html.len(), |i| body_start + i);
        let value = |name: &str| {
            attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        let kind = value("type").unwrap_or("").trim().to_ascii_lowercase();
        if matches!(
            kind.as_str(),
            "" | "module" | "importmap" | "text/javascript" | "application/javascript"
        ) {
            std::hash::Hash::hash(&kind, &mut digest);
            match value("src") {
                Some(src) => std::hash::Hash::hash(src, &mut digest),
                None => std::hash::Hash::hash(&html[body_start..body_end], &mut digest),
            }
        }
        at = body_end;
    }
    std::hash::Hasher::finish(&digest)
}

/// A start tag's attributes, names in lower case, after its name.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return out;
        }
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (text, remaining) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inner = &after[1..];
                    let close = inner.find(quote).unwrap_or(inner.len());
                    (&inner[..close], inner.get(close + 1..).unwrap_or(""))
                }
                _ => {
                    let close = after
                        .find(|c: char| c.is_ascii_whitespace())
                        .unwrap_or(after.len());
                    (&after[..close], &after[close..])
                }
            };
            value = text.to_owned();
            rest = remaining;
        }
        out.push((name, value));
    }
}

/// `html` with the tags at the end of its head, or failing that at the start
/// of its body, or at its start.
pub fn inject(html: &str, generation: &str, from_form: bool) -> String {
    let lower = html.to_ascii_lowercase();
    let at = lower
        .find("</head")
        .or_else(|| {
            let body = lower.find("<body")?;
            Some(body + lower[body..].find('>')? + 1)
        })
        .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + 220);
    out.push_str(&html[..at]);
    out.push_str(&tags(generation, scripts(html), from_form));
    out.push_str(&html[at..]);
    out
}

/// The prefix under which the proxy answers with the app's response as it
/// is, for the frame below.
pub const RAW: &str = "/_sando/raw";

/// A page showing `target` (a path and query) in a frame, for a document
/// that is not HTML, such as a PDF: a script cannot run inside one, so it
/// runs here and reloads the frame on each change.
pub fn frame(target: &str, generation: &str) -> String {
    let target = escape(target);
    let tags = tags(generation, 0, false);
    format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{target}</title>
<style>html,body{{margin:0;height:100%}}iframe{{position:fixed;inset:0;width:100%;height:100%;border:0}}.sando-loading{{visibility:hidden}}</style>
{tags}
</head>
<body><iframe id="sando-frame" src="{RAW}{target}"></iframe></body>
</html>
"#
    )
}

/// Why `sdo dev` answers with its own page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// No app is running: the first build is under way, or a build or the
    /// app failed. The page reloads once one is running.
    Down,
    /// The running app did not answer this request. The page reloads on the
    /// next change rather than at once, which would ask it again and again.
    Unanswered,
}

/// `sdo dev`'s own page, answered when no app answers. The error, if any, is
/// shown over it.
pub fn status(kind: Status, title: &str, message: &str, generation: &str) -> String {
    let (title, message) = (escape(title), escape(message));
    let kind = match kind {
        Status::Down => "down",
        Status::Unanswered => "unanswered",
    };
    let tags = tags(generation, 0, false);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="sando-page" content="{kind}">
<title>{title}</title>
<style>body{{font:14px/1.5 ui-monospace,SFMono-Regular,Menlo,monospace;max-width:40rem;margin:15vh auto;padding:0 1rem;color:#333}}</style>
{tags}
</head>
<body><h1>{title}</h1><p>{message}</p></body>
</html>
"#
    )
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_is_told_from_a_fragment() {
        assert!(is_document(b"<!doctype html><html></html>"));
        assert!(is_document(b"\xef\xbb\xbf\n  <!DOCTYPE HTML>"));
        assert!(is_document(b"<html lang=\"en\">"));
        assert!(!is_document(b"<div id=\"feed\">a patch</div>"));
        assert!(!is_document(b""));
    }

    #[test]
    fn the_tags_go_at_the_end_of_the_head() {
        let page = inject(
            "<!doctype html><HTML><Head><title>t</title></HEAD><body></body>",
            "g1",
            false,
        );
        assert!(
            page.contains(r#"<title>t</title><meta name="sando-generation" content="g1"><meta name="sando-scripts" content=""#),
            "{page}"
        );
        assert!(
            page.contains(r#"<script type="module" src="/_sando/client.js"></script></HEAD>"#),
            "{page}"
        );
    }

    #[test]
    fn without_a_head_the_tags_open_the_body() {
        let page = inject(
            "<!doctype html><body class=\"x\"><p>hi</p></body>",
            "g1",
            false,
        );
        assert!(
            page.starts_with(r#"<!doctype html><body class="x"><meta name="sando-generation""#),
            "{page}"
        );
    }

    #[test]
    fn the_scripts_digest_follows_what_runs_and_ignores_the_rest() {
        let page =
            |head: &str| format!("<!doctype html><html><head>{head}</head><body></body></html>");
        let base = scripts(&page(
            r#"<script type="module" src="/datastar.1.js"></script>"#,
        ));
        assert_eq!(
            base,
            scripts(&page(
                r#"<SCRIPT nonce="abc" src='/datastar.1.js' type=module></SCRIPT>"#
            )),
            "case, quoting, order and a nonce do not count"
        );
        assert_ne!(
            base,
            scripts(&page(
                r#"<script type="module" src="/datastar.2.js"></script>"#
            )),
            "a new script does"
        );
        assert_eq!(
            base,
            scripts(&page(
                r#"<script type="module" src="/datastar.1.js"></script><script type="application/ld+json">{"a":1}</script>"#
            )),
            "data blocks do not run"
        );
        assert_ne!(
            scripts(&page("<script>let a = 1;</script>")),
            scripts(&page("<script>let a = 2;</script>")),
            "an inline script counts by its text"
        );
    }

    #[test]
    fn the_frame_page_escapes_what_it_frames() {
        let page = frame("/cv.pdf?a=1&b=\"2\"", "g1");
        assert!(
            page.contains(r#"src="/_sando/raw/cv.pdf?a=1&amp;b=&quot;2&quot;""#),
            "{page}"
        );
    }
}
