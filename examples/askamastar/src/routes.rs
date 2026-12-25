//! Where everything is. A file is named for the address of its page: `index.rs`
//! is `/`, and `items/id.rs` would be `/items/{id}`. A name that begins with `_`
//! is in no address, and `__root.rs` is what every page has around it.

mod __root;
mod index;

use axum::Router;

use crate::App;

pub fn router() -> Router<App> {
    Router::new().merge(index::router())
}
