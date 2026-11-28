//! Placeholders in configuration strings.
//!
//! A placeholder is `{name}` with a lowercase name, and names something the
//! configuration defines. There is no expression language. Braces that do
//! not form one (`{}`, `${HOME}`, an awk program) are left alone, so shell
//! commands need no escaping.

use super::{Config, Prefix, ResolvedLocale};

/// The placeholders in `text`, in order.
fn placeholders(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices('{').filter_map(|(start, _)| {
        let rest = &text[start + 1..];
        let end = rest.find('}')?;
        let name = &rest[..end];
        let mut chars = name.chars();
        let first = chars.next()?;
        (first.is_ascii_lowercase()
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'))
        .then_some(name)
    })
}

/// Fails on a placeholder in `text` that is not one of `allowed`.
pub(super) fn check(text: &str, allowed: &[&str], key: &str) -> Result<(), String> {
    match placeholders(text).find(|name| !allowed.contains(name)) {
        None => Ok(()),
        Some(name) if allowed.is_empty() => Err(format!(
            "{key}: `{{{name}}}` is not a placeholder here; this key takes none"
        )),
        Some(name) => {
            let allowed: Vec<_> = allowed.iter().map(|a| format!("`{{{a}}}`")).collect();
            Err(format!(
                "{key}: `{{{name}}}` is not a placeholder here; this key takes {}",
                allowed.join(", ")
            ))
        }
    }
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
