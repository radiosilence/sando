//! Template edits that change only literal text, shown before the rebuild
//! that makes them real.
//!
//! askama copies a template's literal text into its output byte for byte, so
//! when an edit leaves every tag as it was, each changed literal can be
//! replaced in the pages the running app renders. The rebuilt app's own
//! render then replaces the patched one, so a patch placed wrongly lasts only
//! as long as the build.
//!
//! Whitespace control (`{%-`, `~%}`, `whitespace = "suppress"`) trims and
//! collapses the whitespace at a literal's edges, so literals are compared
//! and searched for with their edges trimmed.

use std::borrow::Cow;

/// A literal as the running app renders it, and as the template now says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub old: String,
    pub new: String,
}

/// A literal at least this long that occurs more than once in a page is
/// taken to be one literal rendered repeatedly (a loop's body), and replaced
/// everywhere. A shorter one, such as `<li>`, could as well be another
/// template's, so it waits for the rebuild unless it is unique in the page.
const DISTINCT: usize = 20;

/// The literal changes from `old` to `new`, or `None` when anything but
/// literal text changed: a tag, or text added where only whitespace was,
/// which leaves nothing to find it by.
pub fn diff(old: &str, new: &str) -> Option<Vec<Patch>> {
    let (old, new) = (segments(old), segments(new));
    if old.len() != new.len() {
        return None;
    }
    let mut patches = Vec::new();
    for (index, (before, after)) in old.iter().zip(&new).enumerate() {
        // Segments alternate, starting and ending with a literal.
        if index % 2 == 1 {
            if before != after {
                return None;
            }
            continue;
        }
        let (before, after) = (before.trim(), after.trim());
        if before == after {
            continue;
        }
        if before.is_empty() {
            return None;
        }
        patches.push(Patch {
            old: before.to_owned(),
            new: after.to_owned(),
        });
    }
    Some(patches)
}

/// `html` with each patch applied where it can be placed: a literal that
/// occurs once, or one long enough that its repeats are the same literal.
/// Every patch is placed against the page as rendered, so one patch never
/// rewrites what another put there; where two would overlap, the first
/// found wins.
pub fn apply<'a>(html: &'a str, patches: &[Patch]) -> Cow<'a, str> {
    let mut places: Vec<(usize, usize, &str)> = Vec::new();
    for patch in patches {
        let found: Vec<_> = html.match_indices(patch.old.as_str()).collect();
        if found.len() == 1 || (found.len() > 1 && patch.old.len() >= DISTINCT) {
            places.extend(
                found
                    .into_iter()
                    .map(|(at, old)| (at, at + old.len(), patch.new.as_str())),
            );
        }
    }
    if places.is_empty() {
        return Cow::Borrowed(html);
    }
    places.sort_by_key(|&(start, end, _)| (start, end));
    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    for (start, end, new) in places {
        if start < last {
            continue;
        }
        out.push_str(&html[last..start]);
        out.push_str(new);
        last = end;
    }
    out.push_str(&html[last..]);
    Cow::Owned(out)
}

/// The template split at askama's default delimiters into literals and tags,
/// alternating and starting and ending with a literal, which may be empty.
/// Comments nest, as askama's do. An unclosed tag runs to the end, so an
/// edit that leaves one either way is a tag change.
fn segments(source: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = source;
    loop {
        let Some(open) = ["{{", "{%", "{#"]
            .iter()
            .filter_map(|delimiter| rest.find(delimiter))
            .min()
        else {
            out.push(rest);
            return out;
        };
        out.push(&rest[..open]);
        let tag = &rest[open..];
        let end = if tag.starts_with("{#") {
            comment_end(tag)
        } else {
            let close = if tag.starts_with("{{") { "}}" } else { "%}" };
            tag[2..].find(close).map(|i| i + 4)
        };
        match end {
            Some(end) => {
                out.push(&tag[..end]);
                rest = &tag[end..];
            }
            None => {
                out.push(tag);
                out.push("");
                return out;
            }
        }
    }
}

/// The length of the comment `tag` starts with, nested comments included.
fn comment_end(tag: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = 0;
    while index + 1 < tag.len() {
        match &tag.as_bytes()[index..index + 2] {
            b"{#" => {
                depth += 1;
                index += 2;
            }
            b"#}" => {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => index += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_splits_into_alternating_literals_and_tags() {
        assert_eq!(
            segments("<p>{{ name }}</p>{% if x %}y{% endif %}"),
            [
                "<p>",
                "{{ name }}",
                "</p>",
                "{% if x %}",
                "y",
                "{% endif %}",
                ""
            ]
        );
        assert_eq!(segments("plain"), ["plain"]);
        assert_eq!(
            segments("{# a {# b #} c #}d"),
            ["", "{# a {# b #} c #}", "d"]
        );
        assert_eq!(segments("a {{ open"), ["a ", "{{ open", ""]);
    }

    #[test]
    fn a_class_edit_is_a_patch_of_its_literal() {
        let old =
            "<ul>\n  {% for x in xs %}\n  <li class=\"py-1\">{{ x }}</li>\n  {% endfor %}\n</ul>";
        let new =
            "<ul>\n  {% for x in xs %}\n  <li class=\"py-2\">{{ x }}</li>\n  {% endfor %}\n</ul>";
        assert_eq!(
            diff(old, new),
            Some(vec![Patch {
                old: "<li class=\"py-1\">".to_owned(),
                new: "<li class=\"py-2\">".to_owned(),
            }])
        );
    }

    #[test]
    fn a_changed_tag_is_not_a_literal_edit() {
        assert_eq!(diff("<p>{{ a }}</p>", "<p>{{ b }}</p>"), None);
        assert_eq!(diff("<p>{{ a }}</p>", "<p>{{- a }}</p>"), None);
        assert_eq!(diff("<p>{{ a }}</p>", "<p>{{ a }}{{ a }}</p>"), None);
    }

    #[test]
    fn text_where_only_whitespace_was_has_nothing_to_be_found_by() {
        assert_eq!(diff("{{ a }}\n{{ b }}", "{{ a }} and {{ b }}"), None);
    }

    #[test]
    fn whitespace_at_a_literals_edges_is_no_change() {
        assert_eq!(diff("<p>\n  {{ a }}", "<p>\n      {{ a }}"), Some(vec![]));
    }

    #[test]
    fn a_unique_literal_is_replaced_and_a_short_repeated_one_waits() {
        let patch = |old: &str, new: &str| Patch {
            old: old.to_owned(),
            new: new.to_owned(),
        };
        let html = "<li>a</li><li>b</li><h1>Title</h1>";
        assert_eq!(
            apply(html, &[patch("<h1>Title</h1>", "<h1>Heading</h1>")]),
            "<li>a</li><li>b</li><h1>Heading</h1>"
        );
        assert_eq!(apply(html, &[patch("<li>", "<li class=\"x\">")]), html);
    }

    #[test]
    fn one_patch_never_rewrites_what_another_put_there() {
        let patch = |old: &str, new: &str| Patch {
            old: old.to_owned(),
            new: new.to_owned(),
        };
        let html = "<h2>Intro</h2><h2>About</h2>";
        assert_eq!(
            apply(
                html,
                &[
                    patch("<h2>Intro</h2>", "<h2>About</h2>"),
                    patch("<h2>About</h2>", "<h2>Team</h2>"),
                ]
            ),
            "<h2>About</h2><h2>Team</h2>"
        );
    }

    #[test]
    fn a_long_repeated_literal_is_a_loop_and_replaced_everywhere() {
        let row = "<li class=\"py-1 text-sm\">";
        let html = format!("{row}a</li>{row}b</li>");
        let patched = apply(
            &html,
            &[Patch {
                old: row.to_owned(),
                new: "<li class=\"py-2 text-sm\">".to_owned(),
            }],
        );
        assert_eq!(
            patched,
            "<li class=\"py-2 text-sm\">a</li><li class=\"py-2 text-sm\">b</li>"
        );
    }
}
