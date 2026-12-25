//! `/`, the first page.

use askama_gettext::{Translate, Translator};
use askamastar::{Address as _, Page, RouterExt as _, get, view};
use axum::Router;
use axum::extract::State;
use axum::response::Result;

use super::__root::Layout;
use super::about::About;
use crate::Site;

pub fn router() -> Router<Site> {
    Router::new().page::<Home>()
}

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
