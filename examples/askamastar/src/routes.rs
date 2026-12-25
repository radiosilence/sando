//! Written by `sdo` from the files in `routes/`. What is changed here is lost.

use ::askamastar::RouterExt as _;

#[path = "routes"]
pub mod __root {
    #[path = "__root.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod index {
    #[path = "index.rs"]
    mod __file;
    pub use __file::*;

    #[path = "index/-actions.rs"]
    pub mod _actions;
}

#[rustfmt::skip]
pub fn router() -> ::axum::Router<__root::Context> {
    ::axum::Router::new()
        .page::<index::List>()            // GET  /
        .handle(index::_actions::buy)     // POST /bought
        .handle(index::_actions::add)     // POST /items
        .handle(index::_actions::remove)  // POST /items/{id}/remove
        .handle(index::_actions::tick)    // POST /items/{id}/tick
}
