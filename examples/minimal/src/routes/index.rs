//! `/`, which greets whoever its form names.

use askama::Template;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse as _, Response};
use axum::routing::get;
use sando::Assets;
use serde::Deserialize;

use crate::ORIGIN;

pub fn router() -> Router<Assets> {
    Router::new().route("/", get(page))
}

/// What the page's form puts in its address.
#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    name: String,
}

#[derive(Template)]
#[template(path = "index/page.html")]
struct Page {
    canonical: String,
    stylesheet: String,
    name: String,
}

async fn page(State(assets): State<Assets>, Query(asked): Query<Asked>) -> Response {
    html(&Page {
        canonical: format!("{ORIGIN}/"),
        stylesheet: assets.href("style.css"),
        name: asked.name.trim().to_owned(),
    })
}

fn html(template: &impl Template) -> Response {
    match template.render() {
        Ok(page) => Html(page).into_response(),
        Err(error) => {
            eprintln!("rendering: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
