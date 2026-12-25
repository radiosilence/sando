//! `/404`, which is what there is at an address that has no page. `sdo build`
//! writes it as `404.html`, the name that a static host looks for.

use askama_gettext::{Translate, Translator};
use askamastar::{Page, get, instead, view};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Result;

use crate::Site;
use crate::routes::__root::Layout;

#[get("/404")]
pub struct NotFound;

#[view("404/page.html")]
pub struct NotFoundView {
    layout: Layout,
}

impl Page for NotFound {
    type Cx = State<Site>;
    type View = NotFoundView;

    async fn load(&self, site: &State<Site>) -> Result<NotFoundView> {
        let layout = Layout::of(self, site);
        Err(instead(StatusCode::NOT_FOUND, NotFoundView { layout }).into())
    }
}

impl Translate for NotFoundView {
    fn translator(&self) -> Translator<'_> {
        self.layout.translator()
    }
}
