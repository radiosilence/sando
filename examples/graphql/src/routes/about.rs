//! `/about`, where the shop is. It asks the API for nothing, so it is there when
//! that is not.

use askamastar::{Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Shop;
use crate::routes::__root::Layout;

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
