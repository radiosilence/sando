//! `/about`, where the shop is. It asks the API for nothing, so it is there when
//! that is not.

use askamastar::{Page, RouterExt as _, get, view};
use axum::Router;
use axum::extract::State;
use axum::response::Result;

use super::__root::Layout;
use crate::Shop;

pub fn router() -> Router<Shop> {
    Router::new().page::<About>()
}

#[get("/about")]
pub struct About;

#[view("about/page.html")]
pub struct AboutView {
    layout: Layout,
}

impl Page for About {
    type Cx = State<Shop>;
    type View = AboutView;

    async fn load(&self, shop: &State<Shop>) -> Result<AboutView> {
        let layout = Layout::of(self, shop);
        Ok(AboutView { layout })
    }
}
