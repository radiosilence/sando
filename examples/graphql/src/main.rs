//! Serves the site.

use sando::Assets;

use graphql_example::{EMBEDDED, Shop, api::Api, router};

/// Where the API is, unless `API_URL` says otherwise: the pretend one, which
/// `sdo dev` runs.
const API_URL: &str = "http://127.0.0.1:4000/graphql";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("API_URL").unwrap_or_else(|_| API_URL.to_owned());
    let shop = Shop {
        assets: Assets::load(EMBEDDED)?,
        api: Api::at(url)?,
    };
    axum::serve(sando::listener().await?, router(shop))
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
