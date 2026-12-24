//! One page, drawn by a template. This is the site, given its assets.
// sdo-new: binary container
//! `main.rs` serves it.
// sdo-new: end
// sdo-new: workers
//! `fetch` answers for it on Cloudflare, and `main.rs` serves it for `sdo dev`.
// sdo-new: end

use askama::Template;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::map_response;
use axum::response::{Html, IntoResponse as _, Response};
use axum::routing::get;
use sando::Assets;
use serde::Deserialize;

sando::include_config!();

pub fn router(assets: Assets) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(assets.service())
        .layer(map_response(secure))
        .with_state(assets)
}

/// What the page's form puts in its address.
#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    name: String,
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    canonical: String,
    stylesheet: String,
    name: String,
}

async fn home(State(assets): State<Assets>, Query(asked): Query<Asked>) -> Response {
    html(&Home {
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

/// What every response of the site carries.
// sdo-new: workers
/// Cloudflare serves the assets without asking it, and adds only what
/// `dist/_headers` says.
// sdo-new: end
const HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self'; form-action 'self'; frame-ancestors 'none'; \
         base-uri 'none'; object-src 'none'",
    ),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::X_FRAME_OPTIONS, "DENY"),
];

async fn secure(mut response: Response) -> Response {
    for (name, value) in HEADERS {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}
// sdo-new: workers

/// What Cloudflare calls for every address that is not an asset's.
#[cfg(target_family = "wasm")]
#[worker::event(fetch)]
async fn fetch(
    request: worker::HttpRequest,
    _: worker::Env,
    _: worker::Context,
) -> worker::Result<Response> {
    use tower_service::Service as _;

    let assets = Assets::load(EMBEDDED).expect("sdo build names the assets");
    Ok(router(assets).call(request).await?)
}
// sdo-new: end
