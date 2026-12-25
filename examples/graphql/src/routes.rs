//! Where everything is. A file is named for the address of its page: `index.rs`
//! is `/`, and `books/slug.rs` is `/books/{slug}`. A name that begins with `_` is
//! in no address, and `__root.rs` is what every page has around it.

mod __root;
mod about;
mod authors {
    pub mod slug;
}
mod books {
    pub mod slug;
}
mod index;
mod search;

use axum::Router;

use crate::Shop;

pub fn router() -> Router<Shop> {
    Router::new()
        .merge(index::router())
        .merge(books::slug::router())
        .merge(authors::slug::router())
        .merge(search::router())
        .merge(about::router())
        .fallback(__root::elsewhere)
}
