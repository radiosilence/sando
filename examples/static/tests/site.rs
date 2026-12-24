//! The site as a browser asks for it, without a server.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use sando::{Assets, pipeline};
use tempfile::TempDir;
use tower::ServiceExt as _;

use static_example::{LOCALES, Site, router};

/// The site, with its assets published as `sdo` publishes them, for as long as
/// the directory is held. An empty stylesheet stands in for Tailwind's.
fn site() -> (Router, TempDir) {
    let staging = tempfile::tempdir().expect("a directory");
    for asset in std::fs::read_dir("assets").expect("the assets") {
        let asset = asset.expect("an asset");
        std::fs::copy(asset.path(), staging.path().join(asset.file_name())).expect("a copy");
    }
    std::fs::write(staging.path().join("style.css"), "").expect("a stylesheet");

    let published = tempfile::tempdir().expect("a directory");
    let options = pipeline::Options {
        fixed: &["robots.txt".to_owned()],
        origin: None,
    };
    pipeline::publish(staging.path(), published.path(), options).expect("the assets publish");
    let assets = Assets::open(published.path()).expect("the manifest reads");
    (
        router(Site::load(assets).expect("the catalogues load")),
        published,
    )
}

async fn get(site: &Router, path: &str) -> Response {
    let request = Request::get(path).body(Body::empty());
    let answer = site.clone().oneshot(request.expect("a request")).await;
    answer.expect("a router does not fail")
}

#[tokio::test]
async fn every_page_answers_in_every_language() {
    let (site, _published) = site();
    for locale in LOCALES {
        for (path, status) in [
            ("/", StatusCode::OK),
            ("/about", StatusCode::OK),
            ("/404", StatusCode::NOT_FOUND),
        ] {
            let url = locale.url(path);
            assert_eq!(get(&site, &url).await.status(), status, "{url}");
        }
    }
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    let (site, _published) = site();
    for path in ["/", "/404", "/robots.txt", "/nowhere"] {
        let response = get(&site, path).await;
        for name in [
            header::CONTENT_SECURITY_POLICY,
            header::REFERRER_POLICY,
            header::X_CONTENT_TYPE_OPTIONS,
            header::X_FRAME_OPTIONS,
        ] {
            assert!(
                response.headers().contains_key(&name),
                "{path} lacks {name}"
            );
        }
    }
}
