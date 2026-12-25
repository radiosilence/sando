//! Every page of the site, in each of its languages. `sdo build` runs it and
//! writes what it answers into `dist/`.

mod routes;

use std::path::Path;
use std::sync::Arc;

use askama_gettext::{Catalogs, Translator};
use askamastar::{DrawError, RouterExt as _};
use axum::Router;
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::map_response;
use axum::response::Response;
use axum::routing::get;
use sando::{Assets, Locale};

sando::include_config!();

/// What a page is drawn with, in one language.
#[derive(Clone)]
pub struct Site {
    assets: Assets,
    catalogs: Arc<Catalogs>,
    locale: &'static Locale,
}

impl Site {
    fn translator(&self) -> Translator<'_> {
        Translator::new(&self.catalogs, self.locale.code)
    }
}

/// The same pages at the path of each language.
pub fn router(assets: Assets) -> anyhow::Result<Router> {
    let codes: Vec<_> = LOCALES.iter().map(|locale| locale.code).collect();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
    let fuzzy = match FUZZY {
        sando::Fuzzy::Skip => askama_gettext::Fuzzy::Skip,
        sando::Fuzzy::Serve => askama_gettext::Fuzzy::Serve,
    };
    let catalogs = Arc::new(Catalogs::load(&locales, &codes, SOURCE, fuzzy)?);

    let mut router = Router::new().route("/healthz", get(|| async { "ok" }));
    for locale in LOCALES {
        let site = Site {
            assets: assets.clone(),
            catalogs: Arc::clone(&catalogs),
            locale,
        };
        let pages = routes::router().with_state(site);
        router = router.merge(pages.under(locale.prefix));
    }
    Ok(router
        .fallback_service(assets.service())
        .layer(map_response(explain))
        .layer(map_response(secure)))
}

/// What every response carries.
const HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         font-src 'self'; connect-src 'self'; form-action 'self'; frame-ancestors 'none'; \
         base-uri 'none'; object-src 'none'",
    ),
    (header::REFERRER_POLICY, "no-referrer"),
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
