//! What `sdo` and an app tell each other besides HTTP, most of it the asset
//! manifest: which name each source asset is published under.
//!
//! `sdo` writes it into the published directory as JSON, one object mapping
//! each source path (`style.css`, `fonts/mono.woff2`) to its published path
//! (`style.1a2b3c4d.css`), and [`Assets`](crate::Assets) reads it. A fixed
//! asset maps to its own name, and every other published name carries a hash,
//! so the two are told apart by comparing them. Any program can read it, so
//! a server in another language can take part in the same pipeline.

use std::collections::BTreeMap;

/// The manifest's file name inside the published directory. No asset may be
/// published under it.
pub const FILE: &str = "sando-manifest.json";

/// Source path to published path, both relative to their directories and
/// separated by `/`.
pub type Manifest = BTreeMap<String, String>;

/// How a published name that carries its hash is cached: its bytes never
/// change.
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// How a fixed name is cached, since its bytes may change under it.
pub const HOUR: &str = "public, max-age=3600";

/// The variable by which `sdo build` names the published directory to the
/// build script of a program that is to carry its assets.
pub const EMBED: &str = "SANDO_EMBED";

/// The header with which `sdo build` asks for a page that it would prerender.
/// An answer that says `true` in it is the same for everyone until the next
/// build. One that says anything else there says why it is not.
pub const PRERENDER: &str = "sando-prerender";

/// The variable by which `sdo build` names the directory of the prerendered
/// pages to the build script of a program that is to carry them.
pub const EMBED_PAGES: &str = "SANDO_PAGES";

/// The name in that directory of what says which there are.
#[cfg(feature = "config")]
pub const PAGES: &str = "sando-pages.json";

/// The prerendered pages, by the path of each.
#[cfg(feature = "config")]
pub type Pages = BTreeMap<String, Page>;

/// A prerendered page.
#[cfg(feature = "config")]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Page {
    /// The file it is in, beside [`PAGES`].
    pub file: String,
    /// What it was answered with, but for what belongs to one answer alone.
    pub headers: Vec<(String, String)>,
}
