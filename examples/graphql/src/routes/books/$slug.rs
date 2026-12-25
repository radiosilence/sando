//! `/books/{slug}`, one book.

use askamastar::{Address as _, Page, get, view};
use axum::extract::State;
use axum::response::Result;

use crate::Shop;
use crate::api::{Pence, schema};
use crate::routes::__root::Layout;
use crate::routes::authors::_slug::Author;

#[get("/books/{slug}")]
pub struct Book {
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
    book: Option<Shown>,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Book")]
struct Shown {
    title: String,
    year: i32,
    price: Pence,
    about: String,
    author: By,
}

#[derive(cynic::QueryFragment)]
#[cynic(graphql_type = "Author")]
struct By {
    slug: String,
    name: String,
}

#[view("books/$slug/page.html")]
pub struct BookView {
    layout: Layout,
    book: Shown,
}

impl Page for Book {
    type Cx = State<Shop>;
    type View = BookView;

    async fn load(&self, shop: &State<Shop>) -> Result<BookView> {
        let Found { book } = shop.ask(Variables { slug: &self.slug }).await?;
        let Some(book) = book else {
            return Err(shop.missing().into());
        };
        let layout = Layout::of(self, shop);
        Ok(BookView { layout, book })
    }
}
