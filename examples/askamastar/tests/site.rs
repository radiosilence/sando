//! The site as a browser asks for it, without a server.

// sdo-new: koan
use std::io;
// sdo-new: end
use std::path::Path;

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
    let app = App {
        assets: Assets::open(published.path()).expect("the manifest reads"),
        items: Items::open().await.expect("the list opens"),
    };
    (router(app), published)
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

async fn ask(site: &Router, request: Request<Body>) -> Response {
    let answer = site.clone().oneshot(request).await;
    answer.expect("a router does not fail")
}

async fn get(site: &Router, path: &str) -> Response {
    let request = Request::get(path).body(Body::empty());
    ask(site, request.expect("a request")).await
}

async fn post(site: &Router, path: &str, form: String) -> StatusCode {
    let request = Request::post(path)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form.into());
    ask(site, request.expect("a request")).await.status()
}

async fn page(site: &Router) -> String {
    let page = to_bytes(get(site, "/").await.into_body(), usize::MAX).await;
    String::from_utf8(page.expect("the page").to_vec()).expect("text")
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
    let added = post(&site, "/items", "title=Coffee".to_owned()).await;
    assert_eq!(added, StatusCode::SEE_OTHER);

    let page = page(&site).await;
    assert!(page.contains("Coffee"), "{page}");

    for (length, status) in [
        (101, StatusCode::UNPROCESSABLE_ENTITY),
        (100_000, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        let refused = post(&site, "/items", format!("title={}", "x".repeat(length))).await;
        assert_eq!(refused, status, "{length} characters");
    }
}

#[tokio::test]
async fn what_is_ticked_is_bought_once() {
    let (site, _published) = site().await;
    post(&site, "/items", "title=Tea".to_owned()).await;
    let shown = page(&site).await;
    let (before, _) = shown.split_once("Tea").expect("it is on the list");
    let (_, id) = before.rsplit_once("id=\"item-").expect("its row");
    let (id, _) = id.split_once('"').expect("its id");
    post(&site, &format!("/items/{id}/tick"), "done=true".to_owned()).await;

    let press = || post(&site, "/bought", String::new());
    tokio::join!(press(), press(), press());
    let shown = page(&site).await;
    assert!(shown.contains("1 bought so far"), "{shown}");
    assert!(!shown.contains("Tea"), "{shown}");
}
