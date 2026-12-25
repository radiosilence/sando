//! `/`, the first page.

use askama_gettext::{Translate, Translator};
use askamastar::{Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Site;
use crate::routes::__root::Layout;

#[get("/")]
pub struct Home;

#[view("index/page.html")]
pub struct HomeView {
    layout: Layout,
}

impl Page for Home {
    type Cx = State<Site>;
    type View = HomeView;

    async fn load(&self, site: &State<Site>) -> Result<HomeView> {
        let layout = Layout::of(self, site);
        Ok(HomeView { layout })
    }
}

impl Translate for HomeView {
    fn translator(&self) -> Translator<'_> {
        self.layout.translator()
    }
}
