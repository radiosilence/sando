//! What every page has around it.

use std::fmt::Display;

use crate::{App, ORIGIN};

/// What a page is loaded from.
pub type Context = App;

/// What `templates/__root/layout.html` is drawn with.
pub struct Layout {
    pub canonical: String,
    pub stylesheet: String,
}

impl Layout {
    /// For the page at `address`, whatever else its own address asks for.
    pub fn of(address: &impl Display, app: &App) -> Self {
        Self {
            canonical: format!("{ORIGIN}{address}"),
            stylesheet: app.assets.href("style.css"),
        }
    }
}
