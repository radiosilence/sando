//! The example site on askama, Datastar and gettext: a page per locale that
//! askama renders whole, and the same templates sent back as patches over
//! server-sent events when the button or the field asks. Under `sdo dev` the
//! proxy passes those event streams through unbuffered, and an edit to a
//! template's messages is extracted into the catalogues, which the app loads
//! when it restarts.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use askama::Template;
use askama_datastar::{Html, Signals, events, require_datastar_on_post, script};
use askama_gettext::{Catalogs, Translate, Translator};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Router, middleware};
use sando::{Assets, Locale};

sando::include_config!();

#[derive(Template)]
#[template(path = "count.html")]
struct Count<'a> {
    catalogs: &'a Catalogs,
    locale: &'static Locale,
    n: u64,
}

#[derive(Template)]
#[template(path = "greeting.html")]
struct Greeting<'a> {
    catalogs: &'a Catalogs,
    locale: &'static Locale,
    name: &'a str,
}

#[derive(Template)]
#[template(path = "index.html")]
struct Index<'a> {
    catalogs: &'a Catalogs,
    locale: &'static Locale,
    locales: &'static [Locale],
    canonical: String,
    stylesheet: String,
    script: String,
    count: Html,
    greeting: Html,
}

impl Translate for Count<'_> {
    fn translator(&self) -> Translator<'_> {
        Translator::new(self.catalogs, self.locale.code)
    }
}

impl Translate for Greeting<'_> {
    fn translator(&self) -> Translator<'_> {
        Translator::new(self.catalogs, self.locale.code)
    }
}

impl Translate for Index<'_> {
    fn translator(&self) -> Translator<'_> {
        Translator::new(self.catalogs, self.locale.code)
    }
}

#[derive(Clone)]
struct App {
    assets: Assets,
    catalogs: Arc<Catalogs>,
    presses: Arc<AtomicU64>,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Name {
    name: String,
}

fn render(template: &impl Template) -> Result<Html, StatusCode> {
    Html::render(template).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn index(app: &App, locale: &'static Locale) -> Result<Html, StatusCode> {
    let catalogs = &app.catalogs;
    render(&Index {
        catalogs,
        locale,
        locales: LOCALES,
        canonical: format!("{ORIGIN}{}", locale.url("/")),
        stylesheet: app.assets.href("style.css"),
        script: script::url("/datastar.js"),
        count: render(&Count {
            catalogs,
            locale,
            n: app.presses.load(Ordering::Relaxed),
        })?,
        greeting: render(&Greeting {
            catalogs,
            locale,
            name: "",
        })?,
    })
}

fn increment(app: &App, locale: &'static Locale) -> Result<Response, StatusCode> {
    let n = app.presses.fetch_add(1, Ordering::Relaxed) + 1;
    let count = render(&Count {
        catalogs: &app.catalogs,
        locale,
        n,
    })?;
    Ok(events([count.patch().into()]))
}

fn greeting(app: &App, locale: &'static Locale, name: &str) -> Result<Response, StatusCode> {
    let greeting = render(&Greeting {
        catalogs: &app.catalogs,
        locale,
        name: name.trim(),
    })?;
    Ok(events([greeting.patch().into()]))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let codes: Vec<_> = LOCALES.iter().map(|locale| locale.code).collect();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    let fuzzy = match FUZZY {
        sando::Fuzzy::Skip => askama_gettext::Fuzzy::Skip,
        sando::Fuzzy::Serve => askama_gettext::Fuzzy::Serve,
    };
    let app = App {
        assets: Assets::load(EMBEDDED)?,
        catalogs: Arc::new(Catalogs::load(&locales, &codes, SOURCE, fuzzy)?),
        presses: Arc::default(),
    };

    let mut posts = Router::<App>::new();
    let mut pages = Router::<App>::new();
    for locale in LOCALES {
        posts = posts.route(
            &locale.url("/increment"),
            post(move |State(app): State<App>| async move { increment(&app, locale) }),
        );
        pages = pages
            .route(
                &locale.url("/"),
                get(move |State(app): State<App>| async move { index(&app, locale) }),
            )
            .route(
                &locale.url("/greeting"),
                get(
                    move |State(app): State<App>, Signals(Name { name }): Signals<Name>| async move {
                        greeting(&app, locale, &name)
                    },
                ),
            );
    }
    let router = posts
        .layer(middleware::from_fn(require_datastar_on_post))
        .merge(pages)
        .route("/datastar.js", get(script::serve))
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(app.assets.service())
        .with_state(app);

    let listener = sando::listener().await?;
    axum::serve(listener, router)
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
