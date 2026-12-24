//! The site as a browser asks for it, without a server.

// sdo-new: koan
use std::io;
// sdo-new: end
use std::path::Path;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use sando::{Assets, pipeline};
use tower::ServiceExt as _;

use minimal_example::router;

/// What the site answers, with its assets published as `sdo` publishes them.
async fn get(path: &str) -> Response {
    let assets = Path::new("assets");
    // sdo-new: koan
    // An empty stylesheet stands in for Tailwind's.
    let staging = tempfile::tempdir().expect("a directory");
    copy(assets, staging.path()).expect("the assets copy");
    std::fs::write(staging.path().join("style.css"), "").expect("a stylesheet");
    let assets = staging.path();
    // sdo-new: end
    let published = tempfile::tempdir().expect("a directory");
    let options = pipeline::Options {
        fixed: &["robots.txt".to_owned()],
        origin: None,
    };
    pipeline::publish(assets, published.path(), options).expect("the assets publish");
    let site = router(Assets::open(published.path()).expect("the manifest reads"));
    let request = Request::get(path).body(Body::empty());
    let answer = site.oneshot(request.expect("a request")).await;
    answer.expect("a router does not fail")
}
// sdo-new: koan

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir(&to)?;
            copy(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}
// sdo-new: end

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
