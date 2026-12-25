//! What every page has around it.

use askama_gettext::{Translate, Translator};
use askamastar::{Address, view};
use sando::Locale;

use crate::routes::{about::About, index::Home};
use crate::{LOCALES, ORIGIN, Site};

/// What a page is loaded from.
pub type Context = Site;

/// What `templates/__root/layout.html` is drawn with.
pub struct Layout {
    pub nav: Nav,
    site: Site,
    /// The page's address in the language that is served at `/`.
    path: String,
}

/// The links at the top of every page.
#[view("__root/nav.html")]
pub struct Nav {
    site: Site,
}

impl Layout {
    pub fn of(page: &impl Address, site: &Site) -> Self {
        let address = page.to_string();
        let path = address.strip_prefix(site.locale.prefix);
        Self {
            nav: Nav { site: site.clone() },
            site: site.clone(),
            path: path.unwrap_or(&address).to_owned(),
        }
    }

    pub fn translator(&self) -> Translator<'_> {
        self.site.translator()
    }

    pub fn locale(&self) -> &'static Locale {
        self.site.locale
    }

    pub fn locales(&self) -> &'static [Locale] {
        LOCALES
    }

    /// This page in a language, with the origin.
    pub fn canonical(&self, locale: &Locale) -> String {
        format!("{ORIGIN}{}", locale.url(&self.path))
    }

    pub fn asset(&self, name: &str) -> String {
        self.site.assets.href(name)
    }
}

impl Translate for Nav {
    fn translator(&self) -> Translator<'_> {
        self.site.translator()
    }
}
