//! `/`, the list. `index/-actions.rs` is what its forms do.

// sdo-new: plain
use askamastar::Address as _;
// sdo-new: end
use askamastar::{Changes, Page, get, view};
use axum::extract::State;
use axum::response::Result;

use super::_actions::{Add, Buy, LONGEST, Remove, Tick};
use crate::App;
use crate::items::Item;
use crate::routes::__root::Layout;

/// The list, or only what is left of it.
#[get("/")]
pub struct List {
    left: bool,
}

#[view("index/page.html")]
pub struct ListView {
    layout: Layout,
    at: List,
    done: usize,
    total: usize,
    bought: u32,
    items: Vec<Item>,
}

impl Page for List {
    type Cx = State<App>;
    type View = ListView;

    async fn load(&self, app: &State<App>) -> Result<ListView> {
        let mut items = app.items.all().await?;
        let total = items.len();
        let done = items.iter().filter(|item| item.done).count();
        items.retain(|item| !(self.left && item.done));
        Ok(ListView {
            layout: Layout::of(&List::at(), app),
            at: self.clone(),
            done,
            total,
            bought: app.items.bought().await?,
            items,
        })
    }

    fn changes(&self, app: &State<App>) -> Changes {
        app.items.changes()
    }
}
