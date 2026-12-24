//! Serves the site: opens what it keeps, and stands between it and more
//! requests than it can take.

use std::time::Duration;

use askamastar::RouterExt as _;
use axum::error_handling::HandleErrorLayer;
use axum::http::StatusCode;
use axum::{BoxError, Router};
use futures_util::FutureExt as _;
use sando::Assets;
use tower::ServiceBuilder;
use tower::limit::GlobalConcurrencyLimitLayer;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

use askamastar_example::{App, EMBEDDED, items::Items, router};

/// A form here holds a line of text.
const BODY_LIMIT: usize = 64 * 1024;
/// How long an answer may take to begin. The stream of an open page has begun.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How many answers may be begun at once, past which a request is refused.
const IN_FLIGHT: usize = 64;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let app = App {
        assets: Assets::load(EMBEDDED)?,
        items: Items::open().await?,
    };
    // The streams of open pages end with the app, which would otherwise wait
    // for as long as somebody has one open.
    let stopping = shutdown().shared();
    let site = perimeter(router(app)).open_until(stopping.clone());

    axum::serve(sando::listener().await?, site)
        .with_graceful_shutdown(stopping)
        .await?;
    Ok(())
}

/// Innermost first.
fn perimeter(router: Router) -> Router {
    router
        .layer(CatchPanicLayer::new())
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            TIMEOUT,
        ))
        .layer(
            ServiceBuilder::new()
                .layer(HandleErrorLayer::new(|_: BoxError| async {
                    StatusCode::SERVICE_UNAVAILABLE
                }))
                .load_shed()
                .layer(GlobalConcurrencyLimitLayer::new(IN_FLIGHT)),
        )
}

/// SIGINT or SIGTERM: nothing installs a default handler for PID 1 in a
/// container, so an ignored SIGTERM makes every rollout wait out its grace
/// period.
async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("installing a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
