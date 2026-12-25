//! Written by `sdo` from the files in `routes/`. What is changed here is lost.

use ::askamastar::RouterExt as _;

#[path = "routes"]
pub mod __root {
    #[path = "__root.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod _404 {
    #[path = "404.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod about {
    #[path = "about.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod index {
    #[path = "index.rs"]
    mod __file;
    pub use __file::*;
}

#[rustfmt::skip]
pub fn router() -> ::axum::Router<__root::Context> {
    ::axum::Router::new()
        .page::<index::Home>()     // GET  /
        .page::<_404::NotFound>()  // GET  /404
        .page::<about::About>()    // GET  /about
}
