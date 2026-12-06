//! Placeholders in configuration strings.
//!
//! sandō's placeholders are `{assets}` and `{locale}`; there is no expression
//! language. Braces preceded by `$` are never placeholders, so a shell's
//! `${out}` is the shell's. Any other braces are left alone (`{}`, an awk
//! program's `{print}`), with two exceptions that catch mistakes: one of
//! sandō's names where the key does not take it, and a name within two edits
//! of one, such as `{asset}` or `{locales}`. Shell commands need no escaping.

use super::{Config, Prefix, ResolvedLocale};

/// Every name sandō substitutes, wherever it is allowed.
const NAMES: &[&str] = &["assets", "locale"];

/// The text inside each pair of braces not preceded by `$`, in order.
fn braces(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('{').filter_map(|(start, _)| {
        if text[..start].ends_with('$') {
            return None;
        }
        let rest = &text[start + 1..];
        rest.find('}').map(|end| &rest[..end])
    })
}

/// `text` with each `{name}` not preceded by `$` replaced by `value`.
pub fn substitute(text: &str, name: &str, value: &str) -> String {
    let placeholder = format!("{{{name}}}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&placeholder) {
        out.push_str(&rest[..at]);
        if rest[..at].ends_with('$') {
            out.push_str(&placeholder);
        } else {
            out.push_str(value);
        }
        rest = &rest[at + placeholder.len()..];
    }
    out.push_str(rest);
    out
}

/// The number of single-character insertions, deletions and substitutions
/// that turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Fails on one of sandō's names in `text` that is not one of `allowed`,
/// and on a near miss of one.
pub(super) fn check(text: &str, allowed: &[&str], key: &str) -> Result<(), String> {
    for name in braces(text) {
        if NAMES.contains(&name) {
            if allowed.contains(&name) {
                continue;
            }
            if allowed.is_empty() {
                return Err(format!(
                    "{key}: `{{{name}}}` is not a placeholder here; this key takes none"
                ));
            }
            let allowed: Vec<_> = allowed.iter().map(|a| format!("`{{{a}}}`")).collect();
            return Err(format!(
                "{key}: `{{{name}}}` is not a placeholder here; this key takes {}",
                allowed.join(", ")
            ));
        }
        // A length more than two away cannot be within two edits.
        let near = NAMES
            .iter()
            .filter(|known| name.len().abs_diff(known.len()) <= 2)
            .find(|known| distance(name, known) <= 2);
        if let Some(known) = near {
            return Err(format!(
                "{key}: `{{{name}}}` is not a placeholder; did you mean `{{{known}}}`?"
            ));
        }
    }
    Ok(())
}

/// `[prerender].entries`, each with `{locale}` expanded over the locales.
///
/// `{locale}` stands for a whole path segment, so it is written `/{locale}`
/// followed by `/` or the end. The segment and its slash are replaced by the
/// locale's prefix, which is how the source locale under `except-source`
/// lands at `/`.
pub(super) fn entries(config: &Config, locales: &[ResolvedLocale]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |path: String| {
        if !out.contains(&path) {
            out.push(path);
        }
    };
    for (i, entry) in config.prerender.entries.iter().enumerate() {
        let key = format!("prerender.entries[{i}]");
        check(entry, &["locale"], &key)?;
        if !entry.starts_with('/') {
            return Err(format!("{key}: {entry:?} is not a path starting with /"));
        }
        if !entry.contains("{locale}") {
            push(entry.clone());
            continue;
        }
        if config.i18n.is_none() {
            return Err(format!(
                "{key}: {entry:?} uses `{{locale}}`, but there is no [i18n] to expand it over"
            ));
        }
        let whole_segments = entry.match_indices("{locale}").all(|(at, _)| {
            entry[..at].ends_with('/')
                && matches!(
                    entry[at + "{locale}".len()..].chars().next(),
                    None | Some('/')
                )
        });
        if !whole_segments {
            return Err(format!(
                "{key}: {entry:?} must use `{{locale}}` as a whole path segment, as in /{{locale}}/"
            ));
        }
        for locale in locales {
            let path = entry.replace("/{locale}", &locale.prefix);
            push(if path.is_empty() {
                "/".to_owned()
            } else {
                path
            });
        }
    }
    Ok(out)
}

/// The URL prefix of a locale.
pub(super) fn prefix(prefix: Prefix, code: &str, source: &str) -> String {
    match prefix {
        Prefix::ExceptSource if code == source => String::new(),
        _ => format!("/{code}"),
    }
}
