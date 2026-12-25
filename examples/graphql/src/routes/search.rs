//! `/search`, the books that have a text in their title or their author's name.

use askamastar::{Address as _, Page, RouterExt as _, get, view};
use axum::Router;
use axum::extract::State;
use axum::response::Result;

use super::__root::{Layout, Listed};
use crate::Shop;
use crate::api::schema;

pub fn router() -> Router<Shop> {
    Router::new().page::<Search>()
}

#[get("/search")]
pub struct Search {
    q: String,
}

#[derive(cynic::QueryVariables)]
struct Variables<'a> {
    text: &'a str,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Query", variables = "Variables")]
struct Found {
    #[arguments(text: $text)]
    search: Vec<Listed>,
}

#[view("search/page.html")]
pub struct SearchView {
    layout: Layout,
    at: Search,
    /// None until something is searched for.
    books: Option<Vec<Listed>>,
}

impl Page for Search {
    type Cx = State<Shop>;
    type View = SearchView;

    async fn load(&self, shop: &State<Shop>) -> Result<SearchView> {
        let books = match self.q.trim() {
            "" => None,
            text => {
                let Found { search } = shop.ask(Variables { text }).await?;
                Some(search)
            }
        };
        Ok(SearchView {
            layout: Layout::of(&Self::at(), shop),
            at: self.clone(),
            books,
        })
    }
}
