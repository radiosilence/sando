//! A list shared by everyone who has it open, on askamastar: what is added or
//! ticked in one window shows in every other, what is shown is in the address,
//! and all of it works with scripts turned off.
//!
//! This is the site, given its state. `worker.rs` runs it on Cloudflare, and
//! `main.rs` as a server, for `sdo dev` and the tests.

#[cfg_attr(target_family = "wasm", path = "items/durable.rs")]
pub mod items;
mod list;
#[cfg(target_family = "wasm")]
mod worker;

use askamastar::RouterExt as _;
use axum::Router;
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

pub fn router(app: App) -> Router {
    Router::new()
        .page::<list::List>()
        .handle(list::add)
        .handle(list::tick)
        .handle(list::remove)
        .datastar()
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(app.assets.service())
        .layer(map_response(secure))
        .with_state(app)
}

/// What every response carries. Datastar compiles its expressions, which takes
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

async fn secure(mut response: Response) -> Response {
    for (name, value) in HEADERS {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}
