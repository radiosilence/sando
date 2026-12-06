//! `[i18n]`: the locale list checked against its catalogues, and each
//! locale's names and direction derived from CLDR.
//!
//! Names come from `icu_locale::names`, which ICU4X marks unstable. This runs
//! only in `sdo` and build scripts, so an API change costs sandō an exact pin
//! and a fix, never a change to a running site. A name CLDR's compiled data
//! lacks is an error that asks for an `[i18n.overrides]` entry, which is also
//! the whole mechanism should derivation stop working.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use icu_locale::names::{
    DisplayNamesPreferences, LanguageIdentifierDisplayName, RegionDisplayName,
};
use icu_locale::{LanguageIdentifier, Locale, LocaleDirectionality};
use writeable::TryWriteable;

use super::{Error, I18n, pattern};
use crate::Direction;

/// A locale with everything `sando::Locale` carries, owned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocale {
    pub code: String,
    pub name: String,
    pub place: Option<String>,
    pub direction: Direction,
    pub prefix: String,
}

pub(super) fn resolve(i18n: &I18n, root: &Path, file: &Path) -> Result<Vec<ResolvedLocale>, Error> {
    let invalid = |message: String| Error::Invalid {
        path: file.to_owned(),
        message,
    };

    if i18n.locales.is_empty() {
        return Err(invalid(
            "i18n.locales: empty; list at least the source locale".into(),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut parsed = Vec::new();
    for (i, code) in i18n.locales.iter().enumerate() {
        let key = format!("i18n.locales[{i}]");
        if !seen.insert(code.as_str()) {
            return Err(invalid(format!("{key}: {code:?} is listed twice")));
        }
        let locale: Locale = code.parse().map_err(|_| {
            invalid(format!(
                "{key}: {code:?} is not a BCP 47 locale such as en-GB"
            ))
        })?;
        // The code is a URL segment and a file name, so it must be the one
        // spelling of itself: `en-GB`, never `en_GB` or `en-gb`.
        if locale.to_string() != *code {
            return Err(invalid(format!(
                "{key}: {code:?} is written {:?} in canonical form",
                locale.to_string()
            )));
        }
        parsed.push(locale);
    }
    if !seen.contains(i18n.source.as_str()) {
        return Err(invalid(format!(
            "i18n.source: {:?} is not in i18n.locales",
            i18n.source
        )));
    }
    if let Some(code) = i18n
        .overrides
        .keys()
        .find(|code| !seen.contains(code.as_str()))
    {
        return Err(invalid(format!(
            "i18n.overrides.{code:?}: not in i18n.locales"
        )));
    }

    if let Some(catalogues) = &i18n.catalogues {
        pattern::check(catalogues, &["locale"], "i18n.catalogues").map_err(invalid)?;
        check_catalogues(catalogues, &i18n.locales, root, file)?;
    }

    let directions = LocaleDirectionality::new_extended();
    i18n.locales
        .iter()
        .zip(&parsed)
        .map(|(code, locale)| {
            let given = i18n.overrides.get(code);
            let missing = |what: &str, key: &str| {
                invalid(format!(
                    "i18n.locales: CLDR's compiled data has no {what} for {code:?}; set it in [i18n.overrides.\"{code}\"] as `{key}`"
                ))
            };
            let prefs = DisplayNamesPreferences::from(locale);

            let name = match given.and_then(|o| o.name.clone()) {
                Some(name) => name,
                None => language_name(prefs, locale).ok_or_else(|| missing("name", "name"))?,
            };
            let place = match (given.and_then(|o| o.place.clone()), locale.id.region) {
                (Some(place), _) => Some(place),
                (None, Some(region)) => Some(
                    RegionDisplayName::try_new_light(prefs, region)
                        .map(|n| n.to_string())
                        .map_err(|_| missing("place name", "place"))?,
                ),
                (None, None) => None,
            };
            let direction = match given.and_then(|o| o.direction) {
                Some(direction) => direction,
                None => match directions.get(&locale.id) {
                    Some(icu_locale::Direction::RightToLeft) => Direction::Rtl,
                    Some(icu_locale::Direction::LeftToRight) => Direction::Ltr,
                    _ => return Err(missing("direction", "direction")),
                },
            };

            Ok(ResolvedLocale {
                code: code.clone(),
                name,
                place,
                direction,
                prefix: pattern::prefix(i18n.prefix, code, &i18n.source),
            })
        })
        .collect()
}

/// The language's name in itself, without the region: `Deutsch` for both
/// `de-DE` and `de-AT`, since the region has a field of its own. `None` when
/// CLDR's data falls back to the bare code.
fn language_name(prefs: DisplayNamesPreferences, locale: &Locale) -> Option<String> {
    let language = LanguageIdentifier::from(locale.id.language);
    let name =
        LanguageIdentifierDisplayName::try_new_light(prefs, language, Default::default()).ok()?;
    name.as_borrowed()
        .try_write_to_string()
        .ok()
        .map(|s| s.into_owned())
}

/// Every listed locale has a catalogue, and every catalogue belongs to a
/// listed locale, so the list cannot drift from the files.
///
/// The pattern's `{locale}` sits in one path component (`locales/{locale}/…`
/// or `po/{locale}.po`); the directory above it is listed, and an entry whose
/// name fits that component is a catalogue when the pattern, completed with
/// the code the name gives, is an existing file. That code must be listed.
/// Anything else in the directory, such as `messages.pot`, a README or
/// `.DS_Store`, is not a catalogue.
fn check_catalogues(
    pattern: &str,
    locales: &[String],
    root: &Path,
    file: &Path,
) -> Result<(), Error> {
    let invalid = |message: String| Error::Invalid {
        path: file.to_owned(),
        message,
    };
    let Some((before, after)) = pattern.split_once("{locale}") else {
        return Err(invalid(
            "i18n.catalogues: needs `{locale}`, or every locale would share one file".into(),
        ));
    };
    if after.contains("{locale}") {
        return Err(invalid(
            "i18n.catalogues: `{locale}` appears more than once".into(),
        ));
    }

    for code in locales {
        let path = root.join(pattern.replace("{locale}", code));
        if !path.is_file() {
            return Err(invalid(format!(
                "i18n.catalogues: {code:?} has no catalogue at {}",
                path.display()
            )));
        }
    }

    let (dir, name_start) = listing(before);
    let dir = root.join(dir);
    let name_end = after.split('/').next().unwrap_or_default();
    let listing = std::fs::read_dir(&dir).map_err(|source| Error::Read {
        path: dir.clone(),
        source,
    })?;
    let mut unlisted: Vec<PathBuf> = Vec::new();
    for entry in listing.filter_map(Result::ok) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Some(code) = name
            .strip_prefix(name_start)
            .and_then(|rest| rest.strip_suffix(name_end))
        else {
            continue;
        };
        if code.is_empty() || locales.iter().any(|l| l == code) {
            continue;
        }
        if root.join(pattern.replace("{locale}", code)).is_file() {
            unlisted.push(entry.path());
        }
    }
    unlisted.sort();
    match unlisted.first() {
        None => Ok(()),
        Some(path) => Err(invalid(format!(
            "i18n.locales: {} looks like a catalogue, but its locale is not listed; add it to i18n.locales or remove it",
            path.display()
        ))),
    }
}

/// The directory a catalogue pattern's locales are listed from, relative to
/// the root (empty for the root itself), and the start of the component that
/// holds `{locale}`. `before` is the pattern up to `{locale}`.
fn listing(before: &str) -> (&str, &str) {
    before.rsplit_once('/').unwrap_or(("", before))
}

/// What a build script reruns on: each locale's catalogue, and the
/// directory the catalogues are listed from, so adding or removing one
/// reruns the check. The project root is never watched whole, since it holds
/// `target/`, which every build changes.
pub(super) fn watched(pattern: &str, locales: &[String], root: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = locales
        .iter()
        .map(|code| root.join(pattern.replace("{locale}", code)))
        .collect();
    let before = pattern.split_once("{locale}").map_or(pattern, |(b, _)| b);
    let (dir, _) = listing(before);
    if !dir.is_empty() {
        paths.push(root.join(dir));
    }
    paths
}
