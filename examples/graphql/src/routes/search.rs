//! `/search`, the books that have a text in their title or their author's name.

use askamastar::{Address as _, Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Shop;
use crate::api::schema;
use crate::routes::__root::Layout;
use crate::routes::_listed::Listed;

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
struct Matching {
    #[arguments(text: $text)]
    search: Vec<Listed>,
}

#[view("search/page.html")]
pub struct SearchView {
    layout: Layout,
    at: Search,
    found: Found,
}

enum Found {
    /// Nothing is searched for.
    Unasked,
    Books(Vec<Listed>),
    /// The API did not answer. The page is still shown, with what is being typed
    /// in it, and the next letter asks again.
    Unanswered,
}

impl Page for Search {
    type Cx = State<Shop>;
    type View = SearchView;

    async fn load(&self, shop: &State<Shop>) -> Result<SearchView> {
        let found = match self.q.trim() {
            "" => Found::Unasked,
            text => match shop.api.ask(Variables { text }).await {
                Ok(Matching { search }) => Found::Books(search),
                Err(_) => Found::Unanswered,
            },
        };
        Ok(SearchView {
            layout: Layout::of(&Self::at(), shop),
            at: self.clone(),
            found,
        })
    }
}
