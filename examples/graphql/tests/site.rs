//! The site as a browser asks for it, over the pretend API.

use std::path::Path;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use sando::{Assets, pipeline};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt as _;

use graphql_example::{Shop, api::Api, router};

/// The site over the API at `url`, with its assets published as `sdo` publishes
/// them, for as long as the directory is held.
fn over(url: String) -> (Router, TempDir) {
    let published = tempfile::tempdir().expect("a directory");
    let options = pipeline::Options {
        fixed: &["robots.txt".to_owned()],
        origin: None,
    };
    pipeline::publish(Path::new("assets"), published.path(), options).expect("the assets publish");
    let shop = Shop {
        assets: Assets::open(published.path()).expect("the manifest reads"),
        api: Api::at(url).expect("a client"),
    };
    (router(shop), published)
}

async fn site() -> (Router, TempDir) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let at = listener.local_addr().expect("its address");
    tokio::spawn(async { axum::serve(listener, graphql_example_api::router()).await });
    over(format!("http://{at}/graphql"))
}

async fn get(site: &Router, path: &str) -> Response {
    let request = Request::get(path).body(Body::empty()).expect("a request");
    let answer = site.clone().oneshot(request).await;
    answer.expect("a router does not fail")
}

async fn page(site: &Router, path: &str) -> (StatusCode, String) {
    let answer = get(site, path).await;
    let status = answer.status();
    let page = to_bytes(answer.into_body(), usize::MAX).await;
    let page = page.expect("the page").to_vec();
    (status, String::from_utf8(page).expect("text"))
}

/// The titles of the books that a page lists, in its order.
fn listed(page: &str) -> Vec<&str> {
    let links = page.split("<a href=\"/books/").skip(1);
    let titles = links.map(|link| {
        let (_, title) = link.split_once('>').expect("the link's end");
        title.split_once("</a>").expect("the title's end").0
    });
    titles.collect()
}

#[tokio::test]
async fn every_response_carries_the_security_headers() {
    let (site, _published) = site().await;
    for path in ["/", "/books/nothing", "/robots.txt", "/nowhere"] {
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
async fn a_page_shows_what_the_api_has() {
    let (site, _published) = site().await;

    let (status, home) = page(&site, "/").await;
    assert_eq!(status, StatusCode::OK);
    let latest = listed(&home);
    assert_eq!(latest.len(), 6, "{home}");
    assert_eq!(latest[..2], ["The Moonstone", "Villette"]);

    let (status, book) = page(&site, "/books/the-moonstone").await;
    assert_eq!(status, StatusCode::OK);
    assert!(book.contains("<h1>The Moonstone</h1>"), "{book}");
    assert!(book.contains("href=\"/authors/wilkie-collins\""), "{book}");
    assert!(book.contains("£8.99"), "{book}");

    let (status, author) = page(&site, "/authors/wilkie-collins").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed(&author), ["The Moonstone", "The Woman in White"]);
}

#[tokio::test]
async fn a_search_is_of_titles_and_authors() {
    let (site, _published) = site().await;
    for (search, found) in [
        ("moon", vec!["The Moonstone"]),
        ("ELIOT", vec!["Middlemarch", "Silas Marner"]),
        ("", vec![]),
        ("+", vec![]),
    ] {
        let (status, page) = page(&site, &format!("/search?q={search}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed(&page), found, "{search:?}");
    }

    let (_, page) = page(&site, "/search?q=%3Cb%3E").await;
    assert!(page.contains("has “&#60;b&#62;” in it"), "{page}");
}

#[tokio::test]
async fn what_is_not_there_is_not_found() {
    let (site, _published) = site().await;
    for path in ["/books/nothing", "/authors/nobody", "/nowhere"] {
        let (status, page) = page(&site, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(page.contains("<h1>Not found</h1>"), "{path}: {page}");
    }
}

/// Nobody is told more than that it will pass, and what needs nothing of the API
/// goes on.
#[tokio::test]
async fn the_site_outlives_the_api() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let at = listener.local_addr().expect("its address");
    drop(listener);
    let (site, _published) = over(format!("http://{at}/graphql"));

    for path in ["/", "/books/the-moonstone"] {
        let (status, page) = page(&site, path).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert!(page.contains("Please try again"), "{path}: {page}");
        assert!(!page.contains(&at.to_string()), "{path}: {page}");
    }
    let (status, found) = page(&site, "/search?q=moon").await;
    assert_eq!(status, StatusCode::OK);
    assert!(found.contains("value=\"moon\""), "{found}");
    assert!(found.contains("Please try again"), "{found}");

    for path in ["/about", "/search", "/healthz"] {
        let (status, _) = page(&site, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
    }
}

#[cfg(feature = "carried")]
#[tokio::test]
async fn it_works_at_a_path_of_another_site() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let at = listener.local_addr().expect("its address");
    tokio::spawn(async { axum::serve(listener, graphql_example_api::router()).await });
    let api = Api::at(format!("http://{at}/graphql")).expect("a client");
    let site = graphql_example::under("/shop", api).expect("cargo alone builds the assets in");
    let (status, home) = page(&site, "/shop/").await;
    assert_eq!(status, StatusCode::OK);
    let links = ["href=\"/", "src=\"/", "action=\"/"].map(|start| home.split(start).skip(1));
    let links = links
        .into_iter()
        .flatten()
        .filter_map(|rest| rest.split('"').next());
    let links: std::collections::BTreeSet<_> = links.collect();
    assert!(links.contains("shop/books/the-moonstone"), "{links:?}");
    assert!(
        links.iter().any(|to| to.starts_with("shop/style.")),
        "{links:?}"
    );
    for to in links {
        assert!(to.starts_with("shop/"), "{to} is not in the shop");
        assert_eq!(
            get(&site, &format!("/{to}")).await.status(),
            StatusCode::OK,
            "{to}"
        );
    }
}
