//! `_headers`, by which a static host is told to answer with the headers the
//! app answered with, since a file alone has none. Cloudflare and Netlify
//! read it: a path, which may end in `*`, and below it the headers of what
//! matches.
//!
//! Cloudflare reads at most 100 rules, and joins the values of a header that
//! two rules set. So a header is written for the largest directories of which
//! every path has it with one value, and for the rest path by path: no path
//! is then given a header twice, or one it did not have.
//!
//! A directory's rule also holds where there is no file, and a 404 that may be
//! kept for a year stays after the file is there. So how long to keep a file is
//! written for each by itself, unless that is more rules than are read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::bail;

/// The file's name in `dist/`.
pub const FILE: &str = "_headers";

const MOST: usize = 100;

/// Cloudflare passes over a longer line, with no more than a warning.
const LONGEST: usize = 2000;

/// What a host works out for itself from the file it serves, or what
/// belongs to one response rather than to its path.
const NOT_THE_PATHS: &[&str] = &[
    "accept-ranges",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "date",
    "etag",
    "keep-alive",
    "last-modified",
    "server",
    "set-cookie",
    "transfer-encoding",
    "vary",
];

#[derive(Default)]
pub struct Headers {
    paths: BTreeSet<String>,
    /// Each header, as its name and value, and the paths that have it.
    with: BTreeMap<(String, String), BTreeSet<String>>,
}

impl Headers {
    /// Records what `path` answered with.
    pub fn record<'a>(
        &mut self,
        path: &str,
        headers: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) {
        self.paths.insert(path.to_owned());
        for (name, value) in headers {
            if !NOT_THE_PATHS.contains(&name) {
                let header = (name.to_owned(), value.to_owned());
                self.with.entry(header).or_default().insert(path.to_owned());
            }
        }
    }

    /// The file.
    pub fn render(&self) -> anyhow::Result<String> {
        let mut rules = self.rules(|header| header == "cache-control")?;
        if rules.len() > MOST {
            rules = self.rules(|_| false)?;
        }
        if rules.len() > MOST {
            bail!(
                "{FILE} would need {} rules, and Cloudflare reads {MOST}; one rule covers a directory whose files all have the same headers, so assets in a directory of their own need one between them",
                rules.len()
            );
        }
        let mut out = String::new();
        for (path, headers) in rules {
            writeln!(out, "{path}")?;
            for header in headers {
                writeln!(out, "  {header}")?;
            }
        }
        Ok(out)
    }

    /// The headers of each rule, with a rule for every path that has a header
    /// which is `apart`.
    fn rules(&self, apart: fn(&str) -> bool) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
        let mut rules: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for ((name, value), with) in &self.with {
            let covering = if apart(name) {
                with.clone()
            } else {
                self.covering(with)
            };
            let line = format!("{name}: {value}");
            for rule in covering {
                if line.len() > LONGEST {
                    bail!(
                        "{rule} answers with a {name} of {} characters, and Cloudflare reads lines of up to {LONGEST} in {FILE}",
                        value.len()
                    );
                }
                rules.entry(rule).or_default().push(line.clone());
            }
        }
        Ok(rules)
    }

    /// The fewest rules that match every path in `with` and none of the
    /// others.
    fn covering(&self, with: &BTreeSet<String>) -> BTreeSet<String> {
        let mut whole: BTreeMap<&str, bool> = BTreeMap::new();
        let mut rules = BTreeSet::new();
        for path in with {
            let directory = path
                .match_indices('/')
                .map(|(at, _)| &path[..=at])
                .find(|dir| {
                    *whole.entry(dir).or_insert_with(|| {
                        let mut inside = self.paths.iter().filter(|p| p.starts_with(*dir));
                        inside.clone().count() > 1 && inside.all(|path| with.contains(path))
                    })
                });
            rules.insert(match directory {
                Some(directory) => format!("{directory}*"),
                None => path.clone(),
            });
        }
        rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_is_written_once_for_each_directory_that_has_it_throughout() {
        let mut headers = Headers::default();
        let safe = ("x-content-type-options", "nosniff");
        let year = ("cache-control", "immutable");
        headers.record("/", [safe, ("content-type", "text/html")]);
        headers.record("/about/", [safe, ("content-length", "12")]);
        headers.record("/style.1a2b3c4d.css", [safe, year]);
        headers.record("/fonts/a.1a2b3c4d.woff2", [safe, year]);
        headers.record("/fonts/b.1a2b3c4d.woff2", [safe, year]);
        headers.record("/robots.txt", [safe, ("cache-control", "an hour")]);
        assert_eq!(
            headers.render().expect("few rules"),
            "\
/*
  x-content-type-options: nosniff
/fonts/a.1a2b3c4d.woff2
  cache-control: immutable
/fonts/b.1a2b3c4d.woff2
  cache-control: immutable
/robots.txt
  cache-control: an hour
/style.1a2b3c4d.css
  cache-control: immutable
"
        );
    }

    #[test]
    fn a_directory_shares_a_rule_when_its_files_have_too_many() {
        let mut headers = Headers::default();
        headers.record("/", []);
        for i in 0..=MOST {
            headers.record(&format!("/fonts/{i}.woff2"), [("cache-control", "a year")]);
        }
        let rules = headers.render().expect("one rule");
        assert_eq!(rules, "/fonts/*\n  cache-control: a year\n");
    }

    #[test]
    fn a_header_too_long_for_the_host_is_an_error() {
        let mut headers = Headers::default();
        let policy = "x".repeat(LONGEST);
        headers.record("/", [("content-security-policy", policy.as_str())]);
        let error = headers.render().expect_err("a line of 2025");
        assert!(
            error.to_string().contains("content-security-policy"),
            "{error}"
        );
    }

    #[test]
    fn more_rules_than_a_host_reads_are_an_error() {
        let mut headers = Headers::default();
        headers.record("/", []);
        for i in 0..=MOST {
            headers.record(&format!("/{i}.css"), [("cache-control", "immutable")]);
        }
        let error = headers.render().expect_err("a rule each");
        assert!(error.to_string().contains("101 rules"), "{error}");
    }
}
