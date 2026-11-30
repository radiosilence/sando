//! The asset pipeline's hashing and rewriting, for `sdo`: the staged assets
//! in, the published directory and its [`manifest`] out.
//!
//! Each asset is published as `name.hash.ext`, where the hash is the first
//! four bytes of the SHA-256 of what is published, in hex, so a URL names
//! one version of a file and can be cached for a year. Assets listed in
//! `[assets].fixed` keep their names, since something outside the site asks
//! for them by name.
//!
//! Stylesheets and web manifests name other assets, so references in them to
//! a staged asset are rewritten to its published name before their own hash
//! is taken: a stylesheet's name changes when a font it names changes, and a
//! browser never fetches the font at an unhashed URL cached just as hard.

mod rewrite;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::manifest::{self, Manifest};

pub use rewrite::{css_references, json_references};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PipelineError {
    #[error("reading {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("writing {}: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// An asset's path cannot be written in a URL as it stands.
    #[error("{} is not a UTF-8 path", path.display())]
    Path { path: PathBuf },
    /// A stylesheet or manifest is not text, so its references cannot be read.
    #[error("{name} is not UTF-8, so its references cannot be rewritten")]
    NotText { name: String },
    /// `[assets].fixed` names a file that is not among the staged assets.
    #[error("assets.fixed: {name:?} is not among the staged assets")]
    FixedMissing { name: String },
    /// Assets that name each other cannot each be hashed after the other.
    #[error("assets name each other in a cycle: {}", names.join(" -> "))]
    Cycle { names: Vec<String> },
    /// Two assets, or an asset and the manifest, would be published at one path.
    #[error("{first} and {second} would both be published as {published}")]
    Collision {
        first: String,
        second: String,
        published: String,
    },
}

/// What [`publish`] needs besides the directories.
#[derive(Debug, Default, Clone, Copy)]
pub struct Options<'a> {
    /// `[assets].fixed`: source paths published under their own names.
    pub fixed: &'a [String],
    /// `[site].origin`: a reference to a URL on it counts as its path.
    pub origin: Option<&'a str>,
}

/// Publishes every file under `staging` into `out`, which is emptied first,
/// and writes the manifest there. Returns the manifest.
pub fn publish(
    staging: &Path,
    out: &Path,
    options: Options<'_>,
) -> Result<Manifest, PipelineError> {
    let done = resolve(staging, options)?;
    if out.exists() {
        std::fs::remove_dir_all(out).map_err(|source| PipelineError::Write {
            path: out.to_owned(),
            source,
        })?;
    }
    let mut names = Manifest::new();
    for (name, (published, body)) in &done {
        write(&out.join(published), body)?;
        names.insert(name.clone(), published.clone());
    }
    write_manifest(out, &names)?;
    Ok(names)
}

/// What [`republish`] did.
#[derive(Debug)]
pub struct Republished {
    pub manifest: Manifest,
    /// Whether a published name, a fixed asset's bytes or the manifest
    /// changed, which is when a page rendered before may be out of date.
    pub changed: bool,
}

/// Publishes as [`publish`] does, into an `out` that may hold an earlier
/// publication, for `sdo dev`. A hashed name is never removed: an app reads
/// the new manifest only when it next looks, and until then serves the names
/// the old one gave. A hashed name already there already has these bytes; a
/// fixed asset and the manifest are replaced by renaming, so the app never
/// reads half of one, and a fixed asset gone from the staging directory is
/// removed.
pub fn republish(
    staging: &Path,
    out: &Path,
    options: Options<'_>,
) -> Result<Republished, PipelineError> {
    let done = resolve(staging, options)?;
    let mut changed = false;
    let mut names = Manifest::new();
    for (name, (published, body)) in &done {
        let path = out.join(published);
        let current = if name == published {
            std::fs::read(&path)
                .ok()
                .is_some_and(|bytes| bytes == *body)
        } else {
            path.is_file()
        };
        if !current {
            replace(&path, body)?;
            changed = true;
        }
        names.insert(name.clone(), published.clone());
    }
    let previous = std::fs::read_to_string(out.join(manifest::FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Manifest>(&text).ok());
    // A hashed name that is gone names nothing; a fixed one would go on
    // answering with what was removed, or with what is now hashed.
    for (name, published) in previous.iter().flatten() {
        if name == published && names.get(name) != Some(published) {
            match std::fs::remove_file(out.join(published)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(PipelineError::Write {
                        path: out.join(published),
                        source: error,
                    });
                }
                _ => changed = true,
            }
        }
    }
    if previous.as_ref() != Some(&names) {
        write_manifest(out, &names)?;
        changed = true;
    }
    Ok(Republished {
        manifest: names,
        changed,
    })
}

/// Every staged asset's published name and body, references rewritten.
fn resolve(
    staging: &Path,
    options: Options<'_>,
) -> Result<BTreeMap<String, (String, Vec<u8>)>, PipelineError> {
    let mut sources = BTreeMap::new();
    walk(staging, staging, &mut sources)?;
    for name in options.fixed {
        if !sources.contains_key(name) {
            return Err(PipelineError::FixedMissing { name: name.clone() });
        }
    }

    let mut resolver = Resolver {
        sources: &sources,
        options,
        done: BTreeMap::new(),
        visiting: Vec::new(),
    };
    for name in sources.keys() {
        resolver.resolve(name)?;
    }

    let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
    owners.insert(manifest::FILE, "the manifest");
    for (name, (published, _)) in &resolver.done {
        if let Some(first) = owners.insert(published, name) {
            return Err(PipelineError::Collision {
                first: first.to_owned(),
                second: name.clone(),
                published: published.clone(),
            });
        }
    }
    Ok(resolver.done)
}

/// `logo.png` with these bytes becomes `logo.a1b2c3d4.png`: the first four
/// bytes of the body's SHA-256, before the file name's last extension.
pub fn hashed_name(name: &str, body: &[u8]) -> String {
    let hash: String = Sha256::digest(body)[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let (dir, file) = match name.rsplit_once('/') {
        Some((dir, file)) => (format!("{dir}/"), file),
        None => (String::new(), name),
    };
    match file.rsplit_once('.') {
        Some((stem, ext)) => format!("{dir}{stem}.{hash}.{ext}"),
        None => format!("{dir}{file}.{hash}"),
    }
}

/// Whether an asset's references are rewritten: stylesheets, and web
/// manifests by either of their usual names.
pub fn is_rewritten(name: &str) -> Option<Kind> {
    let file = name.rsplit('/').next().unwrap_or(name);
    if file.ends_with(".css") {
        Some(Kind::Css)
    } else if file.ends_with(".webmanifest") || file == "manifest.json" {
        Some(Kind::Json)
    } else {
        None
    }
}

/// How a rewritten asset's references are found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `url(…)` and `@import "…"`.
    Css,
    /// Every string literal.
    Json,
}

/// The staged asset a reference written in the asset `from` names, if any,
/// with the byte range of the reference's last path segment, which is what
/// publishing changes.
///
/// A reference is a path from the root (`/fonts/mono.woff2`), a URL on the
/// origin, or a path relative to `from`'s directory; a query or fragment
/// after it is kept. Anything else (another host, `data:`) is not one.
pub fn target(
    reference: &str,
    from: &str,
    origin: Option<&str>,
) -> Option<(String, std::ops::Range<usize>)> {
    let start = match origin.and_then(|o| reference.strip_prefix(o)) {
        Some(rest) if rest.starts_with('/') => reference.len() - rest.len(),
        Some(_) => return None,
        None => 0,
    };
    let end = reference[start..]
        .find(['?', '#'])
        .map_or(reference.len(), |i| start + i);
    let path = &reference[start..end];
    if path.is_empty() || path.starts_with("//") || has_scheme(path) || path.ends_with('/') {
        return None;
    }
    let joined = match path.strip_prefix('/') {
        Some(absolute) => absolute.to_owned(),
        None => match from.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{path}"),
            None => path.to_owned(),
        },
    };
    let name = normalise(&joined)?;
    let segment = path.rfind('/').map_or(0, |i| i + 1);
    Some((name, start + segment..end))
}

/// Whether a reference starts with a URL scheme (`data:`, `https:`).
fn has_scheme(reference: &str) -> bool {
    let Some(colon) = reference.find(':') else {
        return false;
    };
    let scheme = &reference[..colon];
    scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `a/./b/../c` as `a/c`, or `None` when `..` climbs above the root.
fn normalise(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Publishes assets in dependency order, so an asset's references are
/// rewritten with the published names of what they name.
struct Resolver<'a> {
    sources: &'a BTreeMap<String, Vec<u8>>,
    options: Options<'a>,
    /// Source name to published name and body.
    done: BTreeMap<String, (String, Vec<u8>)>,
    /// The assets being resolved, outermost first, to report a cycle.
    visiting: Vec<String>,
}

impl Resolver<'_> {
    fn resolve(&mut self, name: &str) -> Result<(), PipelineError> {
        if self.done.contains_key(name) {
            return Ok(());
        }
        if let Some(start) = self.visiting.iter().position(|n| n == name) {
            let mut names = self.visiting[start..].to_vec();
            names.push(name.to_owned());
            return Err(PipelineError::Cycle { names });
        }
        let source = &self.sources[name];
        let body = match is_rewritten(name) {
            None => source.clone(),
            Some(kind) => {
                let text = std::str::from_utf8(source).map_err(|_| PipelineError::NotText {
                    name: name.to_owned(),
                })?;
                self.visiting.push(name.to_owned());
                let rewritten = self.rewrite(text, name, kind);
                self.visiting.pop();
                rewritten?.into_bytes()
            }
        };
        let published = if self.options.fixed.iter().any(|f| f == name) {
            name.to_owned()
        } else {
            hashed_name(name, &body)
        };
        self.done.insert(name.to_owned(), (published, body));
        Ok(())
    }

    /// `text` with each reference to a staged asset pointing at its
    /// published name, resolving each first.
    fn rewrite(&mut self, text: &str, from: &str, kind: Kind) -> Result<String, PipelineError> {
        let ranges = match kind {
            Kind::Css => css_references(text),
            Kind::Json => json_references(text),
        };
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for range in ranges {
            let reference = &text[range.clone()];
            let Some((name, segment)) = target(reference, from, self.options.origin) else {
                continue;
            };
            if !self.sources.contains_key(&name) {
                continue;
            }
            self.resolve(&name)?;
            let published = &self.done[&name].0;
            let file = published.rsplit('/').next().unwrap_or(published);
            out.push_str(&text[last..range.start + segment.start]);
            out.push_str(file);
            last = range.start + segment.end;
        }
        out.push_str(&text[last..]);
        Ok(out)
    }
}

/// Every file under `dir`, by its path from `root` with `/` between segments.
fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), PipelineError> {
    let read = |path: &Path, source| PipelineError::Read {
        path: path.to_owned(),
        source,
    };
    for entry in std::fs::read_dir(dir).map_err(|e| read(dir, e))? {
        let path = entry.map_err(|e| read(dir, e))?.path();
        if path.is_dir() {
            walk(root, &path, out)?;
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let name = relative
            .components()
            .map(|c| c.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| PipelineError::Path {
                path: relative.to_owned(),
            })?
            .join("/");
        let body = std::fs::read(&path).map_err(|e| read(&path, e))?;
        out.insert(name, body);
    }
    Ok(())
}

fn write(path: &Path, body: &[u8]) -> Result<(), PipelineError> {
    let failed = |source| PipelineError::Write {
        path: path.to_owned(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(path, body).map_err(failed)
}

/// Writes `body` beside `path` under a temporary name and renames it into
/// place, so a reader never sees half of it.
fn replace(path: &Path, body: &[u8]) -> Result<(), PipelineError> {
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy())
        .unwrap_or_default();
    let temporary = path.with_file_name(format!(".{file}.tmp"));
    write(&temporary, body)?;
    std::fs::rename(&temporary, path).map_err(|source| PipelineError::Write {
        path: path.to_owned(),
        source,
    })
}

/// Writes the manifest by renaming it into place, so an app re-reading it
/// never sees half of one.
pub fn write_manifest(out: &Path, names: &Manifest) -> Result<(), PipelineError> {
    let mut text = serde_json::to_string_pretty(names).unwrap_or_default();
    text.push('\n');
    replace(&out.join(manifest::FILE), text.as_bytes())
}
