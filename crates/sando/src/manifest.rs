//! The asset manifest: which name each source asset is published under.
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
