//! The smallest site on sando: one page per locale from `Sando.toml`, and
//! the built assets. `sdo serve` builds and runs it; the end-to-end tests do
//! the same.

use std::path::PathBuf;

use askama::Template;
use axum::Router;
use axum::response::Html;
use axum::routing::get;
use sando::Locale;
use tower_http::services::ServeDir;

sando::include_config!();

#[derive(Template)]
#[template(path = "index.html")]
struct Index {
    locale: &'static Locale,
    locales: &'static [Locale],
    canonical: String,
}

fn index(locale: &'static Locale) -> Html<String> {
    let page = Index {
        locale,
        locales: LOCALES,
        canonical: format!("{ORIGIN}{}", locale.url("/")),
    };
    Html(
        page.render()
            .expect("the template renders from constants alone"),
    )
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let assets = std::env::var_os("SANDO_ASSETS")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("SANDO_ASSETS is not set; run the site with `sdo serve`"))?;

    let mut app = Router::new().route("/healthz", get(|| async { "ok" }));
    for locale in LOCALES {
        app = app.route(&locale.url("/"), get(move || async move { index(locale) }));
    }
    let app = app.fallback_service(ServeDir::new(assets));

    let listener = sando::listener().await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

/// SIGINT or SIGTERM: nothing installs a default handler for PID 1 in a
/// container, so an ignored SIGTERM makes every rollout wait out its grace
/// period.
async fn shutdown() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("installing a SIGTERM handler");
        tokio::select! {
            _ = interrupt => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    interrupt.await.ok();
}
