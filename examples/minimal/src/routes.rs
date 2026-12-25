//! Where everything is. A file is named for the address of its page: `index.rs`
//! is `/`, and `greetings/name.rs` would be `/greetings/{name}`. Each has a
//! `router` of its own, which is merged into this one.

mod index;

use axum::Router;
use sando::Assets;

pub fn router() -> Router<Assets> {
    Router::new().merge(index::router())
}
