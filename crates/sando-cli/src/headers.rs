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

use crate::crawl::without_html;
use crate::status::warn;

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
            // Cloudflare refuses a line that has a name alone.
            if !value.is_empty() && !NOT_THE_PATHS.contains(&name) {
                let header = (name.to_owned(), value.to_owned());
                self.with.entry(header).or_default().insert(path.to_owned());
            }
        }
    }

    /// The file, ending with the rules that the site wrote itself, which are
    /// the ones a host would pass over if there were too many.
    pub fn render(&self, own: &str) -> anyhow::Result<String> {
        let theirs = own.lines().filter(|line| names_a_path(line)).count();
        let once = self.once();
        let mut fewest = usize::MAX;
        let mut fitting = None;
        for (headers, apart, whole) in [
            (self, true, true),
            (self, false, true),
            (&once, true, false),
            (&once, false, false),
        ] {
            let rules = headers.rules(|header| apart && header == "cache-control")?;
            fewest = fewest.min(rules.len() + theirs);
            if rules.len() + theirs <= MOST {
                if !whole {
                    warn(format_args!(
                        "{FILE} has no rules for the .html names of pages, which with the rest are more than the {MOST} that Cloudflare reads; Cloudflare serves those pages by another name, and a host that does not will leave their headers out"
                    ));
                }
                fitting = Some(rules);
                break;
            }
        }
        let Some(rules) = fitting else {
            bail!(
                "{FILE} would need {fewest} rules, and Cloudflare reads {MOST}; one rule covers a directory whose files all have the same headers, so assets in a directory of their own need one between them"
            );
        };
        let mut out = String::new();
        for (path, headers) in rules {
            writeln!(out, "{path}")?;
            for header in headers {
                writeln!(out, "  {header}")?;
            }
        }
        out.push_str(own);
        Ok(out)
    }

    /// Without the `.html` names of pages that Cloudflare serves by another,
    /// where they are recorded by that one too.
    fn once(&self) -> Self {
        let served =
            |path: &&String| without_html(path).is_none_or(|served| !self.paths.contains(&served));
        let of = |paths: &BTreeSet<String>| paths.iter().filter(served).cloned().collect();
        let with = self.with.iter();
        Self {
            paths: of(&self.paths),
            with: with
                .map(|(header, paths)| (header.clone(), of(paths)))
                .collect(),
        }
    }

    /// The headers of each rule, with a rule for every path that has a header
    /// which is `apart`.
    fn rules(&self, apart: impl Fn(&str) -> bool) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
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

/// Whether a line of the file begins a rule, as Cloudflare reads it.
fn names_a_path(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    first.starts_with('/') || first.contains("://")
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
            headers.render("").expect("few rules"),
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
    fn a_header_without_a_value_is_left_out() {
        let mut headers = Headers::default();
        headers.record("/", [("x-page", ""), ("x-frame-options", "DENY")]);
        assert_eq!(
            headers.render("").expect("few rules"),
            "/\n  x-frame-options: DENY\n"
        );
    }

    #[test]
    fn a_directory_shares_a_rule_when_its_files_have_too_many() {
        let mut headers = Headers::default();
        headers.record("/", []);
        for i in 0..=MOST {
            headers.record(&format!("/fonts/{i}.woff2"), [("cache-control", "a year")]);
        }
        let rules = headers.render("").expect("one rule");
        assert_eq!(rules, "/fonts/*\n  cache-control: a year\n");
    }

    #[test]
    fn a_sites_own_rules_are_among_those_a_host_reads() {
        let mut headers = Headers::default();
        headers.record("/", []);
        for i in 0..MOST {
            headers.record(&format!("/fonts/{i}.woff2"), [("cache-control", "a year")]);
        }
        let apart = headers.render("").expect("a rule each");
        assert!(apart.contains("/fonts/0.woff2\n"), "{apart}");
        let own = "# Everything\n/*\n  x-frame-options: DENY\n";
        let rules = headers.render(own).expect("two rules");
        assert_eq!(rules, format!("/fonts/*\n  cache-control: a year\n{own}"));
    }

    #[test]
    fn a_page_has_one_rule_when_two_for_each_are_too_many() {
        let mut headers = Headers::default();
        headers.record("/style.css", [("cache-control", "a year")]);
        for i in 0..60 {
            headers.record(&format!("/{i}"), [("cache-control", "none")]);
            headers.record(&format!("/{i}.html"), [("cache-control", "none")]);
        }
        let rules = headers.render("").expect("61 rules");
        assert!(rules.contains("/59\n  cache-control: none\n"), "{rules}");
        assert!(!rules.contains(".html"), "{rules}");
    }

    #[test]
    fn a_header_too_long_for_the_host_is_an_error() {
        let mut headers = Headers::default();
        let policy = "x".repeat(LONGEST);
        headers.record("/", [("content-security-policy", policy.as_str())]);
        let error = headers.render("").expect_err("a line of 2025");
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
        let error = headers.render("").expect_err("a rule each");
        assert!(error.to_string().contains("101 rules"), "{error}");
    }
}
