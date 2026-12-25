//! Written by `sdo` from the files in `routes/`. What is changed here is lost.

use ::askamastar::RouterExt as _;

#[path = "routes"]
pub mod __root {
    #[path = "__root.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes/-listed.rs"]
pub mod _listed;

#[path = "routes"]
pub mod about {
    #[path = "about.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod authors {
    #[path = "authors"]
    pub mod slug {
        #[path = "$slug.rs"]
        mod __file;
        pub use __file::*;
    }
}

#[path = "routes"]
pub mod books {
    #[path = "books"]
    pub mod slug {
        #[path = "$slug.rs"]
        mod __file;
        pub use __file::*;
    }
}

#[path = "routes"]
pub mod index {
    #[path = "index.rs"]
    mod __file;
    pub use __file::*;
}

#[path = "routes"]
pub mod search {
    #[path = "search.rs"]
    mod __file;
    pub use __file::*;
}

#[rustfmt::skip]
pub fn router() -> ::axum::Router<__root::Context> {
    ::axum::Router::new()
        .page::<index::Home>()            // GET  /
        .page::<about::About>()           // GET  /about
        .page::<authors::slug::Author>()  // GET  /authors/{slug}
        .page::<books::slug::Book>()      // GET  /books/{slug}
        .page::<search::Search>()         // GET  /search
        .fallback(__root::not_found)
}
