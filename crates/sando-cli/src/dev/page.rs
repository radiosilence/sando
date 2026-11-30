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
/// so a page served just before a switch catches up, and the script.
fn tags(generation: &str) -> String {
    format!(
        r#"<meta name="sando-generation" content="{generation}"><script type="module" src="{CLIENT}"></script>"#
    )
}

/// `html` with the tags at the end of its head, or failing that at the start
/// of its body, or at its start.
pub fn inject(html: &str, generation: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let at = lower
        .find("</head")
        .or_else(|| {
            let body = lower.find("<body")?;
            Some(body + lower[body..].find('>')? + 1)
        })
        .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + 160);
    out.push_str(&html[..at]);
    out.push_str(&tags(generation));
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
    let tags = tags(generation);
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

/// `sdo dev`'s own page, answered while no app is running: before the first
/// build finishes, or after a build or the app has failed. It reloads when an
/// app is running again, and the error, if any, is shown over it.
pub fn status(title: &str, message: &str, generation: &str) -> String {
    let (title, message) = (escape(title), escape(message));
    let tags = tags(generation);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="sando-page" content="status">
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
        );
        assert!(
            page.contains(r#"<title>t</title><meta name="sando-generation" content="g1"><script type="module" src="/_sando/client.js"></script></HEAD>"#),
            "{page}"
        );
    }

    #[test]
    fn without_a_head_the_tags_open_the_body() {
        let page = inject("<!doctype html><body class=\"x\"><p>hi</p></body>", "g1");
        assert!(
            page.starts_with(r#"<!doctype html><body class="x"><meta name="sando-generation""#),
            "{page}"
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
