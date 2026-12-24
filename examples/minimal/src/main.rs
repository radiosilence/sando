//! Serves the site.

use sando::Assets;

use minimal_example::{EMBEDDED, router};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let site = router(Assets::load(EMBEDDED)?);
    axum::serve(sando::listener().await?, site)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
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
