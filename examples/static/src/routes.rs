//! Where everything is. A file is named for the address of its page: `index.rs`
//! is `/`, `about.rs` is `/about`, and `posts/slug.rs` would be `/posts/{slug}`.
//! `__root.rs` is what every page has around it.

mod _404;
mod __root;
mod about;
mod index;

use axum::Router;

use crate::Site;

pub fn router() -> Router<Site> {
    Router::new()
        .merge(index::router())
        .merge(about::router())
        .merge(_404::router())
}
