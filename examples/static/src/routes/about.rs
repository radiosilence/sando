//! `/about`.

use askama_gettext::{Translate, Translator};
use askamastar::{Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Site;
use crate::routes::__root::Layout;

#[get("/about")]
pub struct About;

#[view("about/page.html")]
pub struct AboutView {
    layout: Layout,
}

impl Page for About {
    type Cx = State<Site>;
    type View = AboutView;

    async fn load(&self, site: &State<Site>) -> Result<AboutView> {
        let layout = Layout::of(self, site);
        Ok(AboutView { layout })
    }
}

impl Translate for AboutView {
    fn translator(&self) -> Translator<'_> {
        self.layout.translator()
    }
}
