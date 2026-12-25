//! A list shared by everyone who has it open, on askamastar: what is added or
//! ticked in one window shows in every other, what is shown is in the address,
//! and all of it works with scripts turned off.
//!
//! This is the site, given its state. `worker.rs` runs it on Cloudflare, and
//! `main.rs` as a server, for `sdo dev` and the tests.

#[cfg_attr(target_family = "wasm", path = "items/durable.rs")]
pub mod items;
mod routes;
#[cfg(target_family = "wasm")]
mod worker;

use askamastar::{DrawError, RouterExt as _};
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::get;
use items::Items;
use sando::Assets;

sando::include_config!();

#[derive(Clone)]
pub struct App {
    pub assets: Assets,
    pub items: Items,
}

/// A form here holds a line of text.
const BODY_LIMIT: usize = 64 * 1024;

pub fn router(app: App) -> Router {
    routes::router()
        .datastar()
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(app.assets.service())
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(map_response(explain))
        .layer(map_response(secure))
        .with_state(app)
}

/// What every response of the site carries. Cloudflare serves the assets without
/// asking it, and adds only what `dist/_headers` says. Datastar compiles its expressions, which takes
/// `'unsafe-eval'`, and `Back` reads the `Referer`, which stays within the site.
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

/// Gives a response what every one carries.
pub async fn secure(mut response: Response) -> Response {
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
        #[cfg(target_family = "wasm")]
        ::worker::console_error!("drawing a page: {error}");
        #[cfg(not(target_family = "wasm"))]
        eprintln!("drawing a page: {error}");
    }
    response
}
