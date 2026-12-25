//! The built assets at run time: their published URLs for templates, and a
//! tower service that serves them.
//!
//! `sdo` publishes the assets into the directory `SANDO_ASSETS` names, with a
//! [`manifest`](crate::manifest) of the name each was published under. A
//! program that `sdo build` makes to be deployed as one file, or as a Worker,
//! carries them instead, in the `EMBEDDED` its build script writes. A hashed
//! name never changes its bytes, so it is served to be cached for a year; a
//! fixed name may, so it is served for an hour.

#[cfg(not(target_family = "wasm"))]
mod directory;
#[cfg(not(target_family = "wasm"))]
mod memory;

use std::convert::Infallible;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body_util::BodyExt as _;
use http_body_util::combinators::UnsyncBoxBody;
use tower_service::Service;

#[cfg(not(target_family = "wasm"))]
use self::directory::Directory;
use crate::Embedded;

/// The variable naming the published directory.
pub const VAR: &str = "SANDO_ASSETS";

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

/// The published assets. Cloning shares them.
#[derive(Debug, Clone)]
pub struct Assets {
    source: Arc<Source>,
    /// What each address begins with, of a site that is not at the root of its
    /// origin: `/shop`, or nothing.
    under: Arc<str>,
}

/// Where the published assets are.
#[derive(Debug)]
enum Source {
    #[cfg(not(target_family = "wasm"))]
    Directory(Directory),
    Embedded(&'static [Embedded]),
}

impl Assets {
    /// The assets this program carries, or those in the directory
    /// `SANDO_ASSETS` names when it carries none:
    ///
    /// ```ignore
    /// sando::include_config!();
    ///
    /// let assets = sando::Assets::load(EMBEDDED)?;
    /// ```
    ///
    /// The app reads the directory under `sdo dev` and `sdo serve`, and needs
    /// nothing beside it once `sdo build` has made it a binary or a Worker.
    pub fn load(embedded: Option<&'static [Embedded]>) -> Result<Self, AssetsError> {
        match embedded {
            Some(assets) => Ok(Self::of(Source::Embedded(assets))),
            #[cfg(not(target_family = "wasm"))]
            None => Self::from_env(),
            #[cfg(target_family = "wasm")]
            None => Err(AssetsError::Unset),
        }
    }

    /// The assets in the directory `SANDO_ASSETS` names.
    #[cfg(not(target_family = "wasm"))]
    pub fn from_env() -> Result<Self, AssetsError> {
        let dir = std::env::var_os(VAR).ok_or(AssetsError::Unset)?;
        Self::open(dir)
    }

    /// The assets `sdo` published into `dir`.
    #[cfg(not(target_family = "wasm"))]
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, AssetsError> {
        Directory::open(dir.into()).map(|dir| Self::of(Source::Directory(dir)))
    }

    fn of(source: Source) -> Self {
        Self {
            source: Arc::new(source),
            under: "".into(),
        }
    }

    /// The same assets, for a site that is at `path` of another: `href` then
    /// begins with it. The router that puts the site there takes it off again
    /// before [`service`](Self::service) is asked, as axum's `nest` does.
    ///
    /// What one asset says of another, such as a `url()` in a stylesheet, was
    /// written as they were published, and is from the root unless it is
    /// relative.
    #[must_use]
    pub fn under(&self, path: &str) -> Self {
        Self {
            source: Arc::clone(&self.source),
            under: path.trim_end_matches('/').into(),
        }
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
        let published = match &*self.source {
            #[cfg(not(target_family = "wasm"))]
            Source::Directory(dir) => dir.published(name),
            Source::Embedded(assets) => assets
                .iter()
                .find(|asset| asset.name == name)
                .map(|asset| asset.published.to_owned())
                .ok_or_else(|| assets.iter().map(|asset| asset.name.to_owned()).collect()),
        };
        match published {
            Ok(published) => format!("{}/{published}", self.under),
            Err(names) => {
                let names: Vec<_> = names;
                panic!("no asset `{name}`. Available: {}", names.join(", "))
            }
        }
    }

    /// The directory the assets are published in, unless the program carries
    /// them.
    pub fn dir(&self) -> Option<&Path> {
        match &*self.source {
            #[cfg(not(target_family = "wasm"))]
            Source::Directory(dir) => Some(dir.path()),
            Source::Embedded(_) => None,
        }
    }

    /// A tower service answering each published name with its file, and
    /// anything else, the manifest and the source names included, with 404.
    /// For axum: `router.fallback_service(assets.service())`.
    ///
    /// A Worker's assets are served in front of it, so what reaches this
    /// there is no asset, and the answer is always 404.
    pub fn service(&self) -> AssetService {
        AssetService(self.clone())
    }
}

/// The body [`AssetService`] answers with.
pub type Body = UnsyncBoxBody<Bytes, std::io::Error>;

type Answer = Pin<Box<dyn Future<Output = Result<Response<Body>, Infallible>> + Send>>;

/// Serves the published assets: see [`Assets::service`].
#[derive(Debug, Clone)]
pub struct AssetService(
    #[cfg_attr(
        target_family = "wasm",
        expect(dead_code, reason = "a Worker's assets are served in front of it")
    )]
    Assets,
);

impl<B: Send + 'static> Service<Request<B>> for AssetService {
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Answer;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    #[cfg(not(target_family = "wasm"))]
    fn call(&mut self, request: Request<B>) -> Self::Future {
        let path = request.uri().path().strip_prefix('/').unwrap_or_default();
        let path = percent_encoding::percent_decode_str(path)
            .decode_utf8_lossy()
            .into_owned();
        let answer = match &*self.0.source {
            Source::Directory(dir) => dir.is_hashed(&path).map(|is_hashed| {
                let file = tower_http::services::ServeFile::new(dir.path().join(path));
                served(file, request, is_hashed)
            }),
            Source::Embedded(assets) => assets
                .iter()
                .find(|asset| asset.published == path)
                .and_then(|asset| Some((asset.name != path, asset.bytes?)))
                .map(|(is_hashed, bytes)| served(memory::file(bytes), request, is_hashed)),
        };
        answer.unwrap_or_else(|| Box::pin(async { Ok(not_found()) }))
    }

    #[cfg(target_family = "wasm")]
    fn call(&mut self, _: Request<B>) -> Self::Future {
        Box::pin(async { Ok(not_found()) })
    }
}

/// What `file` answers `request` with, cached as its name allows.
#[cfg(not(target_family = "wasm"))]
fn served<S, R, B>(mut file: S, request: Request<R>, is_hashed: bool) -> Answer
where
    S: Service<Request<R>, Response = Response<B>, Error = Infallible>,
    S::Future: Send + 'static,
    B: http_body_util::BodyExt<Data = Bytes, Error = std::io::Error> + Send + 'static,
{
    use http::header::{CACHE_CONTROL, HeaderValue};

    use crate::manifest::{HOUR, IMMUTABLE};

    let cache = HeaderValue::from_static(if is_hashed { IMMUTABLE } else { HOUR });
    let answer = file.call(request);
    Box::pin(async move {
        let Ok(mut response) = answer.await;
        if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
            response.headers_mut().insert(CACHE_CONTROL, cache);
        }
        Ok(response.map(|body| body.boxed_unsync()))
    })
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
    use http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_RANGE, CONTENT_TYPE, RANGE};

    use super::*;
    use crate::manifest::{self, HOUR, IMMUTABLE, Manifest};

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
    fn a_site_under_another_names_its_assets_there() {
        let dir = published(&[], &[("style.css", "style.1a2b3c4d.css")]);
        let assets = Assets::open(dir.path()).expect("the manifest reads");
        for path in ["/shop", "/shop/"] {
            let href = assets.under(path).href("style.css");
            assert_eq!(href, "/shop/style.1a2b3c4d.css");
        }
        assert_eq!(assets.under("/").href("style.css"), "/style.1a2b3c4d.css");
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
            response.headers()[CONTENT_TYPE],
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

    const EMBEDDED: &[Embedded] = &[
        Embedded {
            name: "robots.txt",
            published: "robots.txt",
            bytes: Some(b"User-agent: *"),
        },
        Embedded {
            name: "style.css",
            published: "style.1a2b3c4d.css",
            bytes: Some(b"body{}"),
        },
        Embedded {
            name: "video.mp4",
            published: "video.1a2b3c4d.mp4",
            bytes: None,
        },
    ];

    #[tokio::test]
    async fn what_the_program_carries_is_served_as_from_a_directory() {
        let assets = Assets::load(Some(EMBEDDED)).expect("they are built in");
        assert_eq!(assets.href("style.css"), "/style.1a2b3c4d.css");
        assert_eq!(assets.dir(), None);

        let response = get(&assets, "/style.1a2b3c4d.css").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[CACHE_CONTROL], IMMUTABLE);
        assert_eq!(response.headers()[CONTENT_TYPE], "text/css");
        assert_eq!(response.headers()[ACCEPT_RANGES], "bytes");
        let body = response.into_body().collect().await.expect("the body");
        assert_eq!(body.to_bytes(), "body{}");

        let response = get(&assets, "/robots.txt").await;
        assert_eq!(response.headers()[CACHE_CONTROL], HOUR);
        for path in ["/style.css", "/", "/video.1a2b3c4d.mp4"] {
            let status = get(&assets, path).await.status();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn part_of_what_the_program_carries_can_be_asked_for() {
        let assets = Assets::load(Some(EMBEDDED)).expect("they are built in");
        let request = Request::get("/style.1a2b3c4d.css").header(RANGE, "bytes=4-5");
        let request = request.body(()).expect("a request");
        let Ok(response) = assets.service().call(request).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[CONTENT_RANGE], "bytes 4-5/6");
        let body = response.into_body().collect().await.expect("the body");
        assert_eq!(body.to_bytes(), "{}");
    }

    #[test]
    #[should_panic(
        expected = "no asset `missing.css`. Available: robots.txt, style.css, video.mp4"
    )]
    fn href_lists_what_the_program_carries() {
        Assets::of(Source::Embedded(EMBEDDED)).href("missing.css");
    }
}
