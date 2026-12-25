//! A bookshop's website. The shop's books and authors are in an API, which is
//! asked for them in GraphQL (`api.rs`), and a page asks for what it shows
//! beside the view that shows it (`routes/`).

pub mod api;
mod routes;

use askamastar::{DrawError, RouterExt as _};
use axum::Router;
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::get;
use sando::{Assets, AssetsError};

use api::Api;

sando::include_config!();

/// What a page is drawn with.
#[derive(Clone)]
pub struct Shop {
    pub assets: Assets,
    pub api: Api,
}

pub fn router(shop: Shop) -> Router {
    routes::router()
        .datastar()
        .route("/healthz", get(|| async { "ok" }))
        .layer(map_response(explain))
        .layer(map_response(secure))
        .layer(sando::prerendered(PRERENDERED))
        .with_state(shop)
}

/// The site at `path` of another, with the assets that the feature `carried`
/// builds in. Without that, they are where `sdo` says.
pub fn under(path: &str, api: Api) -> Result<Router, AssetsError> {
    let assets = Assets::load(EMBEDDED)?.under(path);
    Ok(router(Shop { assets, api }).under(path))
}

/// What every response carries. Datastar compiles its expressions, which takes
/// `'unsafe-eval'`.
const HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; script-src 'self' 'unsafe-eval'; style-src 'self'; \
         img-src 'self' data:; font-src 'self'; connect-src 'self'; form-action 'self'; \
         frame-ancestors 'none'; base-uri 'none'; object-src 'none'",
    ),
    (header::REFERRER_POLICY, "same-origin"),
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

/// Says why a page could not be drawn, which whoever asked for it is not told.
async fn explain(response: Response) -> Response {
    if let Some(DrawError(error)) = response.extensions().get() {
        eprintln!("drawing a page: {error}");
    }
    response
}
