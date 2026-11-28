//! Finding references in stylesheets and web manifests, as byte ranges, so
//! a rewrite changes those bytes and leaves every other byte as it was.
//!
//! Neither scanner is a full parser. Each finds what a browser would fetch
//! from the file, skips what cannot be a reference (CSS comments and strings
//! outside `url()` and `@import`, JSON strings with escapes), and leaves
//! deciding whether a reference names a staged asset to the caller.

use std::ops::Range;

/// The URL in each `url(…)` and `@import "…"`, quotes excluded. A comment or
/// a string elsewhere (`content: "url(x)"`) holds none, and an unquoted URL
/// with an escape in it is left out rather than misread.
pub fn css_references(css: &str) -> Vec<Range<usize>> {
    let bytes = css.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"/*") {
            i = css[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |end| i + 2 + end + 2);
        } else if matches!(bytes[i], b'"' | b'\'') {
            let close = string_close(bytes, i);
            if css[..i].trim_end().ends_with("@import") {
                out.push(i + 1..close);
            }
            i = close + 1;
        } else if is_url_function(css, i) {
            let (range, end) = url_argument(css, i + 4);
            out.extend(range);
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Whether `url(` starts at `i`, in any case, as a function rather than the
/// end of a longer name.
fn is_url_function(css: &str, i: usize) -> bool {
    css.get(i..i + 4)
        .is_some_and(|s| s.eq_ignore_ascii_case("url("))
        && css[..i]
            .bytes()
            .next_back()
            .is_none_or(|b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

/// The URL inside `url(` from `start`, just after the parenthesis, and where
/// the function ends.
fn url_argument(css: &str, start: usize) -> (Option<Range<usize>>, usize) {
    let bytes = css.as_bytes();
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
        let quote = string_close(bytes, i);
        let after = (quote + 1).min(bytes.len());
        let close = css[after..]
            .find(')')
            .map_or(bytes.len(), |c| after + c + 1);
        let inner = i + 1..quote;
        let escaped = css[inner.clone()].contains('\\');
        return ((!escaped).then_some(inner), close);
    }
    let Some(close) = css[i..].find(')').map(|c| i + c) else {
        return (None, bytes.len());
    };
    let value = css[i..close].trim_end();
    let range = i..i + value.len();
    let usable = !value.is_empty() && !value.contains(['\\', '"', '\'']);
    (usable.then_some(range), close + 1)
}

/// The index of the quote closing the string opening at `start`, or the end
/// of the text for a string never closed.
fn string_close(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return i,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The contents of each JSON string literal without an escape in it, quotes
/// excluded. An escaped string is left alone, since its bytes are not the
/// path they spell.
pub fn json_references(json: &str) -> Vec<Range<usize>> {
    let bytes = json.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let close = string_close(bytes, i);
            let inner = i + 1..close;
            if !json[inner.clone()].contains('\\') {
                out.push(inner);
            }
            i = close + 1;
        } else {
            i += 1;
        }
    }
    out
}
