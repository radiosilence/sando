//! Serves the site to `sdo`, which develops it and writes it into `dist/`.

use sando::Assets;

use static_example::{EMBEDDED, router};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let site = router(Assets::load(EMBEDDED)?)?;
    axum::serve(sando::listener().await?, site)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("installing a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
