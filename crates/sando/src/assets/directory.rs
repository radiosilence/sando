//! The assets in the directory `sdo` published, as its manifest names them.
//!
//! A debug build reads the manifest again whenever it changes on disk, so
//! `sdo dev` can publish a new stylesheet under a new name without
//! restarting the app. A release build reads it once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};
use std::time::SystemTime;

use super::AssetsError;
use crate::manifest::{self, Manifest};

#[derive(Debug)]
pub struct Directory {
    path: PathBuf,
    manifest: PathBuf,
    state: RwLock<State>,
}

#[derive(Debug)]
struct State {
    /// Source name to published name.
    names: Manifest,
    /// Published name to whether it carries a hash.
    published: BTreeMap<String, bool>,
    /// The manifest's modification time and length when it was read.
    stamp: Option<(SystemTime, u64)>,
}

impl State {
    fn read(path: &Path) -> Result<Self, AssetsError> {
        let metadata = std::fs::metadata(path).map_err(|source| AssetsError::Read {
            path: path.to_owned(),
            source,
        })?;
        let text = std::fs::read_to_string(path).map_err(|source| AssetsError::Read {
            path: path.to_owned(),
            source,
        })?;
        let names: Manifest =
            serde_json::from_str(&text).map_err(|source| AssetsError::Malformed {
                path: path.to_owned(),
                source,
            })?;
        let published = names
            .iter()
            .map(|(name, published)| (published.clone(), name != published))
            .collect();
        Ok(Self {
            names,
            published,
            stamp: stamp(&metadata),
        })
    }
}

fn stamp(metadata: &std::fs::Metadata) -> Option<(SystemTime, u64)> {
    Some((metadata.modified().ok()?, metadata.len()))
}

impl Directory {
    pub fn open(path: PathBuf) -> Result<Self, AssetsError> {
        let manifest = path.join(manifest::FILE);
        let state = State::read(&manifest)?;
        Ok(Self {
            path,
            manifest,
            state: RwLock::new(state),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The name `name` is published under, or the names there are.
    pub fn published(&self, name: &str) -> Result<String, Vec<String>> {
        let state = self.current();
        match state.names.get(name) {
            Some(published) => Ok(published.clone()),
            None => Err(state.names.keys().cloned().collect()),
        }
    }

    /// Whether `path` (a URL path without its leading `/`) is published, and
    /// if so whether it carries a hash.
    pub fn is_hashed(&self, path: &str) -> Option<bool> {
        self.current().published.get(path).copied()
    }

    fn current(&self) -> RwLockReadGuard<'_, State> {
        self.refresh();
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// In a debug build, reads the manifest again when its modification time
    /// or length has changed. A manifest that cannot be read keeps the one
    /// before it: `sdo` replaces it by renaming, so that is a moment between
    /// two good ones rather than a state to serve.
    fn refresh(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let Ok(metadata) = std::fs::metadata(&self.manifest) else {
            return;
        };
        let current = stamp(&metadata);
        let known = self
            .state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .stamp;
        if current.is_none() || current == known {
            return;
        }
        if let Ok(state) = State::read(&self.manifest) {
            *self.state.write().unwrap_or_else(PoisonError::into_inner) = state;
        }
    }
}
