//! What every page has around it.

use askama_gettext::Translator;
use askamastar::Address;
use sando::Locale;

use crate::{LOCALES, ORIGIN, Site};

/// What `templates/__root/layout.html` is drawn with.
pub struct Layout {
    site: Site,
    /// The page's address in the language that is served at `/`.
    path: String,
}

impl Layout {
    pub fn of(page: &impl Address, site: &Site) -> Self {
        let address = page.to_string();
        let path = address.strip_prefix(site.locale.prefix);
        Self {
            site: site.clone(),
            path: path.unwrap_or(&address).to_owned(),
        }
    }

    pub fn translator(&self) -> Translator<'_> {
        Translator::new(&self.site.catalogs, self.locale().code)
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
