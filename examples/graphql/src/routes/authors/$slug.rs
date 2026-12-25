//! `/authors/{slug}`, an author and their books.

use askamastar::{Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Shop;
use crate::api::schema;
use crate::routes::__root::Layout;
use crate::routes::_listed::Listed;

#[get("/authors/{slug}")]
pub struct Author {
    slug: String,
}

#[derive(cynic::QueryVariables)]
struct Variables<'a> {
    slug: &'a str,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Query", variables = "Variables")]
struct Found {
    #[arguments(slug: $slug)]
    author: Option<Shown>,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Author")]
struct Shown {
    name: String,
    about: String,
    books: Vec<Listed>,
}

#[view("authors/$slug/page.html")]
pub struct AuthorView {
    layout: Layout,
    author: Shown,
}

impl Page for Author {
    type Cx = State<Shop>;
    type View = AuthorView;

    async fn load(&self, shop: &State<Shop>) -> Result<AuthorView> {
        let Found { author } = shop.ask(Variables { slug: &self.slug }).await?;
        let Some(author) = author else {
            return Err(shop.missing().into());
        };
        let layout = Layout::of(self, shop);
        Ok(AuthorView { layout, author })
    }
}
