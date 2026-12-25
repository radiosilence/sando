//! A site on sandō in axum and askama: one page per locale from `Sando.toml`, and
//! the built assets at their hashed names. `sdo serve` builds and runs it,
//! `sdo build` crawls it into `dist/`; the end-to-end tests do both.

use askama::Template;
use axum::Router;
use axum::response::{Html, IntoResponse};
use axum::routing::get;
use sando::manifest::PRERENDER;
use sando::{Assets, Locale};

sando::include_config!();

#[derive(Template)]
#[template(path = "index.html")]
struct Index {
    locale: &'static Locale,
    locales: &'static [Locale],
    canonical: String,
    stylesheet: String,
}

/// The page, which is drawn from constants, so `sdo build` is told that it can
/// draw it once for everyone.
fn index(locale: &'static Locale, assets: &Assets) -> impl IntoResponse + use<> {
    let page = Index {
        locale,
        locales: LOCALES,
        canonical: format!("{ORIGIN}{}", locale.url("/")),
        stylesheet: assets.href("style.css"),
    };
    let html = page
        .render()
        .expect("the template renders from constants alone");
    ([(PRERENDER, "true")], Html(html))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let assets = Assets::load(EMBEDDED)?;

    let mut app = Router::new().route("/healthz", get(|| async { "ok" }));
    for locale in LOCALES {
        let assets = assets.clone();
        app = app.route(
            &locale.url("/"),
            get(move || async move { index(locale, &assets) }),
        );
    }
    let app = app.fallback_service(assets.service());
    let app = app.layer(sando::prerendered(PRERENDERED));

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
