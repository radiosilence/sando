//! `/`, what has come in lately.

use askamastar::{Page, RouterExt as _, get, view};
use axum::Router;
use axum::extract::State;
use axum::response::Result;

use super::__root::{Layout, Listed};
use crate::Shop;
use crate::api::schema;

pub fn router() -> Router<Shop> {
    Router::new().page::<Home>()
}

#[get("/")]
pub struct Home;

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Query")]
struct Latest {
    #[arguments(first: 6)]
    books: Vec<Listed>,
}

#[view("index/page.html")]
pub struct HomeView {
    layout: Layout,
    books: Vec<Listed>,
}

impl Page for Home {
    type Cx = State<Shop>;
    type View = HomeView;

    async fn load(&self, shop: &State<Shop>) -> Result<HomeView> {
        let Latest { books } = shop.ask(()).await?;
        let layout = Layout::of(self, shop);
        Ok(HomeView { layout, books })
    }
}
