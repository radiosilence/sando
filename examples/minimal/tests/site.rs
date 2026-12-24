//! The site as a browser asks for it, without a server.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use sando::{Assets, pipeline};
use tower::ServiceExt as _;

use minimal_example::router;

/// What the site answers, with empty files in place of its assets.
async fn get(path: &str) -> Response {
    let (assets, published) = (
        tempfile::tempdir().expect("a directory"),
        tempfile::tempdir().expect("a directory"),
    );
    for name in ["style.css", "robots.txt"] {
        std::fs::write(assets.path().join(name), "").expect("an asset");
    }
    let options = pipeline::Options {
        fixed: &["robots.txt".to_owned()],
        origin: None,
    };
    pipeline::publish(assets.path(), published.path(), options).expect("the assets publish");
    let site = router(Assets::open(published.path()).expect("the manifest reads"));
    let request = Request::get(path).body(Body::empty());
    let answer = site.oneshot(request.expect("a request")).await;
    answer.expect("a router does not fail")
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    for (path, status) in [
        ("/", StatusCode::OK),
        ("/robots.txt", StatusCode::OK),
        ("/nowhere", StatusCode::NOT_FOUND),
    ] {
        let response = get(path).await;
        assert_eq!(response.status(), status, "{path}");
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
async fn a_name_is_greeted_as_it_was_typed() {
    let page = to_bytes(get("/?name=Ada+%3Cb%3E").await.into_body(), usize::MAX).await;
    let page = String::from_utf8(page.expect("the page").to_vec()).expect("text");
    assert!(page.contains("Hello, Ada &#60;b&#62;</h1>"), "{page}");
}
