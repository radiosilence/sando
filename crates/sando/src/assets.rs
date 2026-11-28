//! The built assets at run time: their published URLs for templates, and a
//! tower service that serves them.
//!
//! `sdo` publishes the assets into the directory `SANDO_ASSETS` names, with a
//! [manifest](crate::manifest) of the name each was published under. A
//! hashed name never changes its bytes, so it is served to be cached for a
//! year; a fixed name may, so it is served for an hour.
//!
//! A debug build reads the manifest again whenever it changes on disk, so
//! `sdo dev` can publish a new stylesheet under a new name without
//! restarting the app. A release build reads it once.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, PoisonError, RwLock};
use std::task::{Context, Poll};
use std::time::SystemTime;

use bytes::Bytes;
use http::header::{CACHE_CONTROL, HeaderValue};
use http::{Request, Response, StatusCode};
use http_body_util::BodyExt as _;
use http_body_util::combinators::UnsyncBoxBody;
use tower_http::services::ServeFile;
use tower_service::Service;

use crate::manifest::{self, Manifest};

/// The variable naming the published directory.
pub const VAR: &str = "SANDO_ASSETS";

/// For a name that carries its hash: its bytes never change.
pub const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// For a fixed name, whose bytes may change under it.
pub const HOUR: &str = "public, max-age=3600";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AssetsError {
    /// Nothing says where the assets are. Run the app under `sdo`, or set
    /// `SANDO_ASSETS` to a directory `sdo` published.
    #[error("{VAR} is not set; run the app with sdo")]
    Unset,
    #[error("reading {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The manifest is not the JSON object `sdo` writes.
    #[error("reading {}: {source}", path.display())]
    Malformed {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// The published assets. Cloning shares one manifest.
#[derive(Debug, Clone)]
pub struct Assets(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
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

impl Assets {
    /// The assets in the directory `SANDO_ASSETS` names.
    pub fn from_env() -> Result<Self, AssetsError> {
        let dir = std::env::var_os(VAR).ok_or(AssetsError::Unset)?;
        Self::open(dir)
    }

    /// The assets `sdo` published into `dir`.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, AssetsError> {
        let dir = dir.into();
        let manifest = dir.join(manifest::FILE);
        let state = State::read(&manifest)?;
        Ok(Self(Arc::new(Inner {
            dir,
            manifest,
            state: RwLock::new(state),
        })))
    }

    /// The URL of the asset whose source path is `name`: `/logo.a1b2c3d4.png`
    /// for `logo.png`.
    ///
    /// # Panics
    ///
    /// When no asset has that name, listing those there are. Templates name
    /// assets as literals, so an unknown one is a mistake in the template, and
    /// the page that names it fails rather than linking to nothing.
    pub fn href(&self, name: &str) -> String {
        self.refresh();
        let state = self.0.state.read().unwrap_or_else(PoisonError::into_inner);
        match state.names.get(name) {
            Some(published) => format!("/{published}"),
            None => {
                let available: Vec<_> = state.names.keys().map(String::as_str).collect();
                panic!("no asset `{name}`. Available: {}", available.join(", "))
            }
        }
    }

    /// The directory the assets are published in.
    pub fn dir(&self) -> &Path {
        &self.0.dir
    }

    /// A tower service answering each published name with its file, and
    /// anything else, the manifest and the source names included, with 404.
    /// For axum: `router.fallback_service(assets.service())`.
    pub fn service(&self) -> AssetService {
        AssetService(self.clone())
    }

    /// Whether `path` (a URL path without its leading `/`) is published, and
    /// if so whether it carries a hash.
    fn lookup(&self, path: &str) -> Option<bool> {
        self.refresh();
        let state = self.0.state.read().unwrap_or_else(PoisonError::into_inner);
        state.published.get(path).copied()
    }

    /// In a debug build, reads the manifest again when its modification time
    /// or length has changed. A manifest that cannot be read keeps the one
    /// before it: `sdo` replaces it by renaming, so that is a moment between
    /// two good ones rather than a state to serve.
    fn refresh(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let Ok(metadata) = std::fs::metadata(&self.0.manifest) else {
            return;
        };
        let current = stamp(&metadata);
        let known = self
            .0
            .state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .stamp;
        if current.is_none() || current == known {
            return;
        }
        if let Ok(state) = State::read(&self.0.manifest) {
            *self.0.state.write().unwrap_or_else(PoisonError::into_inner) = state;
        }
    }
}

/// The body [`AssetService`] answers with.
pub type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// Serves the published assets: see [`Assets::service`].
#[derive(Debug, Clone)]
pub struct AssetService(Assets);

impl<B: Send + 'static> Service<Request<B>> for AssetService {
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request<B>) -> Self::Future {
        let path = request.uri().path().strip_prefix('/').unwrap_or_default();
        let path = percent_encoding::percent_decode_str(path).decode_utf8_lossy();
        let Some(hashed) = self.0.lookup(&path) else {
            return Box::pin(async { Ok(not_found()) });
        };
        let mut file = ServeFile::new(self.0.dir().join(path.as_ref()));
        let cache = HeaderValue::from_static(if hashed { IMMUTABLE } else { HOUR });
        Box::pin(async move {
            let Ok(mut response) = file.call(request).await;
            if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
                response.headers_mut().insert(CACHE_CONTROL, cache);
            }
            Ok(response.map(|body| body.boxed_unsync()))
        })
    }
}

fn not_found() -> Response<Body> {
    let body = http_body_util::Full::new(Bytes::from_static(b"not found"))
        .map_err(|never| match never {})
        .boxed_unsync();
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn published(files: &[(&str, &str)], names: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        for (name, body) in files {
            std::fs::write(dir.path().join(name), body).expect("writing an asset");
        }
        let manifest: Manifest = names
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect();
        std::fs::write(
            dir.path().join(manifest::FILE),
            serde_json::to_string(&manifest).expect("a manifest"),
        )
        .expect("writing the manifest");
        dir
    }

    async fn get(assets: &Assets, path: &str) -> Response<Body> {
        let request = Request::get(path).body(()).expect("a request");
        let Ok(response) = assets.service().call(request).await;
        response
    }

    #[test]
    fn href_names_the_published_file() {
        let dir = published(&[], &[("style.css", "style.1a2b3c4d.css")]);
        let assets = Assets::open(dir.path()).expect("the manifest reads");
        assert_eq!(assets.href("style.css"), "/style.1a2b3c4d.css");
    }

    #[test]
    #[should_panic(expected = "no asset `missing.css`. Available: robots.txt, style.css")]
    fn href_panics_on_an_unknown_name_listing_the_known_ones() {
        let dir = published(
            &[],
            &[
                ("style.css", "style.1a2b3c4d.css"),
                ("robots.txt", "robots.txt"),
            ],
        );
        Assets::open(dir.path())
            .expect("the manifest reads")
            .href("missing.css");
    }

    #[test]
    fn a_missing_manifest_names_its_path() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let error = Assets::open(dir.path()).expect_err("no manifest");
        assert!(error.to_string().contains(manifest::FILE), "{error}");
    }

    #[test]
    fn a_debug_build_reads_a_changed_manifest_again() {
        let dir = published(&[], &[("style.css", "style.1a2b3c4d.css")]);
        let assets = Assets::open(dir.path()).expect("the manifest reads");
        // The length changes too, so this holds where modification times
        // are coarse.
        std::fs::write(
            dir.path().join(manifest::FILE),
            r#"{"style.css":"style.99999999.css","extra.css":"extra.00000000.css"}"#,
        )
        .expect("rewriting the manifest");
        assert_eq!(assets.href("style.css"), "/style.99999999.css");
    }

    #[tokio::test]
    async fn a_hashed_name_is_served_immutable_and_a_fixed_one_for_an_hour() {
        let dir = published(
            &[
                ("style.1a2b3c4d.css", "body{}"),
                ("robots.txt", "User-agent: *"),
            ],
            &[
                ("style.css", "style.1a2b3c4d.css"),
                ("robots.txt", "robots.txt"),
            ],
        );
        let assets = Assets::open(dir.path()).expect("the manifest reads");

        let response = get(&assets, "/style.1a2b3c4d.css").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], IMMUTABLE);
        assert_eq!(
            response.headers()[http::header::CONTENT_TYPE],
            "text/css",
            "the type follows the extension"
        );
        let body = response.into_body().collect().await.expect("the body");
        assert_eq!(body.to_bytes(), "body{}");

        let response = get(&assets, "/robots.txt").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], HOUR);
    }

    #[tokio::test]
    async fn only_published_names_are_served() {
        let dir = published(
            &[("style.css", "source"), ("style.1a2b3c4d.css", "body{}")],
            &[("style.css", "style.1a2b3c4d.css")],
        );
        let assets = Assets::open(dir.path()).expect("the manifest reads");
        for path in [
            "/style.css",
            &format!("/{}", manifest::FILE),
            "/",
            "/../etc/passwd",
        ] {
            assert_eq!(
                get(&assets, path).await.status(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }
}
