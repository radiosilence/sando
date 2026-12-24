//! The site as a browser asks for it, without a server.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use sando::{Assets, pipeline};
use tempfile::TempDir;
use tower::ServiceExt as _;

use askamastar_example::{App, items::Items, router};

/// The site, with its assets published as `sdo` publishes them, for as long as
/// the directory is held.
async fn site() -> (Router, TempDir) {
    let published = tempfile::tempdir().expect("a directory");
    let options = pipeline::Options {
        fixed: &["robots.txt".to_owned()],
        origin: None,
    };
    pipeline::publish("assets".as_ref(), published.path(), options).expect("the assets publish");
    let app = App {
        assets: Assets::open(published.path()).expect("the manifest reads"),
        items: Items::open().await.expect("the list opens"),
    };
    (router(app), published)
}

async fn ask(site: &Router, request: Request<Body>) -> Response {
    let answer = site.clone().oneshot(request).await;
    answer.expect("a router does not fail")
}

async fn get(site: &Router, path: &str) -> Response {
    let request = Request::get(path).body(Body::empty());
    ask(site, request.expect("a request")).await
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    let (site, _published) = site().await;
    for path in ["/", "/robots.txt", "/nowhere"] {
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

#[tokio::test]
async fn what_is_added_is_on_the_list() {
    let (site, _published) = site().await;
    let request = Request::post("/items")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body("title=Coffee".into());
    let added = ask(&site, request.expect("a request")).await;
    assert_eq!(added.status(), StatusCode::SEE_OTHER);

    let page = to_bytes(get(&site, "/").await.into_body(), usize::MAX).await;
    let page = String::from_utf8(page.expect("the page").to_vec()).expect("text");
    assert!(page.contains("Coffee"), "{page}");

    for (length, status) in [
        (101, StatusCode::UNPROCESSABLE_ENTITY),
        (100_000, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        let request = Request::post("/items")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(format!("title={}", "x".repeat(length)).into());
        let refused = ask(&site, request.expect("a request")).await;
        assert_eq!(refused.status(), status, "{length} characters");
    }
}
