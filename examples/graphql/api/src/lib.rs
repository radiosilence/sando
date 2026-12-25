//! A pretend API: what a bookshop has, as GraphQL over HTTP. It stands for the
//! shop, the CMS or the listings that a site takes its content from, so the site
//! knows no more of it than its address and its schema.

mod catalogue;

use async_graphql::{ComplexObject, EmptyMutation, EmptySubscription, Object, Request, Response};
use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};

use catalogue::{AUTHORS, Author, BOOKS, Book};

pub type Schema = async_graphql::Schema<Query, EmptyMutation, EmptySubscription>;

pub fn schema() -> Schema {
    Schema::new(Query, EmptyMutation, EmptySubscription)
}

/// The API, at `/graphql`.
pub fn router() -> Router {
    Router::new()
        .route("/graphql", post(answer))
        .with_state(schema())
}

async fn answer(State(schema): State<Schema>, Json(asked): Json<Request>) -> Json<Response> {
    Json(schema.execute(asked).await)
}

pub struct Query;

#[Object]
impl Query {
    /// The books, the one that came in last first.
    async fn books(&self, #[graphql(desc = "How many at most.")] first: usize) -> Vec<Book> {
        BOOKS.iter().take(first).copied().collect()
    }

    async fn book(&self, slug: String) -> Option<Book> {
        BOOKS.iter().find(|book| book.slug == slug).copied()
    }

    async fn author(&self, slug: String) -> Option<Author> {
        AUTHORS.iter().find(|author| author.slug == slug).copied()
    }

    /// The books that have a text in their title or their author's name,
    /// whatever its case.
    async fn search(&self, text: String) -> Vec<Book> {
        let text = text.to_lowercase();
        let has = |of: &str| of.to_lowercase().contains(&text);
        let found = BOOKS
            .iter()
            .filter(|book| has(book.title) || has(book.by().name));
        found.copied().collect()
    }
}

#[ComplexObject]
impl Book {
    async fn author(&self) -> Author {
        self.by()
    }
}

#[ComplexObject]
impl Author {
    /// Those of their books that the shop has.
    async fn books(&self) -> Vec<Book> {
        let theirs = BOOKS.iter().filter(|book| book.author == self.slug);
        theirs.copied().collect()
    }
}

#[cfg(test)]
mod tests {
    /// The site is compiled against a copy, as it would be against a copy of
    /// somebody else's.
    #[test]
    fn the_site_has_this_schema() {
        let has = include_str!("../../schema.graphql");
        assert_eq!(
            has,
            super::schema().sdl(),
            "`cargo run --package graphql-example-api -- schema` writes it"
        );
    }
}
