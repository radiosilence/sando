//! Every page of the site, in each of its languages. `sdo build` runs it and
//! writes what it answers into `dist/`.

use std::path::Path;
use std::sync::Arc;

use askama::Template;
use askama_gettext::{Catalogs, Translate, Translator};
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::map_response;
use axum::response::{Html, IntoResponse as _, Response};
use axum::routing::get;
use sando::{Assets, Locale};

sando::include_config!();

/// The pages, each at its path in every language. A page is a template, a
/// struct with what it shows, and a line here.
const PAGES: [(&str, Draw); 3] = [
    ("/", |page| html(&Home { page })),
    ("/about", |page| html(&About { page })),
    ("/404", |page| {
        (StatusCode::NOT_FOUND, html(&NotFound { page })).into_response()
    }),
];

type Draw = fn(Page<'_>) -> Response;

#[derive(Template)]
#[template(path = "home.html")]
struct Home<'a> {
    page: Page<'a>,
}

#[derive(Template)]
#[template(path = "about.html")]
struct About<'a> {
    page: Page<'a>,
}

#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFound<'a> {
    page: Page<'a>,
}

impl Translate for Home<'_> {
    fn translator(&self) -> Translator<'_> {
        self.page.translator()
    }
}

impl Translate for About<'_> {
    fn translator(&self) -> Translator<'_> {
        self.page.translator()
    }
}

impl Translate for NotFound<'_> {
    fn translator(&self) -> Translator<'_> {
        self.page.translator()
    }
}

/// What the site is drawn with.
pub struct Site {
    assets: Assets,
    catalogs: Catalogs,
}

impl Site {
    pub fn load(assets: Assets) -> anyhow::Result<Self> {
        let codes: Vec<_> = LOCALES.iter().map(|locale| locale.code).collect();
        let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let fuzzy = match FUZZY {
            sando::Fuzzy::Skip => askama_gettext::Fuzzy::Skip,
            sando::Fuzzy::Serve => askama_gettext::Fuzzy::Serve,
        };
        Ok(Self {
            assets,
            catalogs: Catalogs::load(&locales, &codes, SOURCE, fuzzy)?,
        })
    }
}

/// One page in one language: what `layout.html` asks of it.
#[derive(Clone, Copy)]
struct Page<'a> {
    site: &'a Site,
    locale: &'static Locale,
    path: &'static str,
}

impl<'a> Page<'a> {
    fn translator(&self) -> Translator<'a> {
        Translator::new(&self.site.catalogs, self.locale.code)
    }

    fn locales(&self) -> &'static [Locale] {
        LOCALES
    }

    /// This page in another language, with the origin.
    fn canonical(&self, locale: &Locale) -> String {
        format!("{ORIGIN}{}", locale.url(self.path))
    }

    fn asset(&self, name: &str) -> String {
        self.site.assets.href(name)
    }

    /// A link to `path` in this language, marked when it leads here.
    fn link(&self, path: &str) -> Link {
        Link {
            href: self.locale.url(path),
            here: self.path == path,
        }
    }
}

struct Link {
    href: String,
    here: bool,
}

fn html(template: &impl Template) -> Response {
    match template.render() {
        Ok(page) => Html(page).into_response(),
        Err(error) => {
            eprintln!("rendering: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub fn router(site: Site) -> Router {
    let assets = site.assets.service();
    let mut router = Router::new().route("/healthz", get(|| async { "ok" }));
    for locale in LOCALES {
        for (path, draw) in PAGES {
            router = router.route(
                &locale.url(path),
                get(move |State(site): State<Arc<Site>>| async move {
                    draw(Page {
                        site: &site,
                        locale,
                        path,
                    })
                }),
            );
        }
    }
    router
        .fallback_service(assets)
        .layer(map_response(secure))
        .with_state(Arc::new(site))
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
