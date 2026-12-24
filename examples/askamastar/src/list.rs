//! The list's page, and what its forms do.

// sdo-new: plain
use askamastar::Address as _;
// sdo-new: end
use askamastar::{Back, Changes, Page, get, post, view};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Redirect, Result};

use crate::items::Item;
use crate::{App, ORIGIN};

/// The most characters in a title.
const LONGEST: usize = 100;

/// The list, or only what is left of it.
#[get("/")]
pub struct List {
    left: bool,
}

#[post("/items")]
pub struct Add {
    title: String,
}

#[post("/items/{id}/tick")]
pub struct Tick {
    id: u32,
    done: bool,
}

#[post("/items/{id}/remove")]
pub struct Remove {
    id: u32,
}

/// Takes what is ticked off the list, and adds it to what has been bought.
#[post("/bought")]
pub struct Buy;

#[view("list.html")]
pub struct ListView {
    at: List,
    canonical: String,
    stylesheet: String,
    done: usize,
    total: usize,
    bought: u32,
    items: Vec<Item>,
    longest: usize,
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
            at: self.clone(),
            canonical: format!("{ORIGIN}/"),
            stylesheet: app.assets.href("style.css"),
            done,
            total,
            bought: app.items.bought().await?,
            items,
            longest: LONGEST,
        })
    }

    fn changes(&self, app: &State<App>) -> Changes {
        app.items.changes()
    }
}

pub async fn add(State(app): State<App>, back: Back, Add { title }: Add) -> Result<Redirect> {
    let title = title.trim();
    if title.chars().count() > LONGEST {
        return Err((StatusCode::UNPROCESSABLE_ENTITY, "That is too long.").into());
    }
    if !title.is_empty() {
        app.items.add(title).await?;
    }
    Ok(back.or(&List::at()))
}

pub async fn tick(State(app): State<App>, back: Back, Tick { id, done }: Tick) -> Result<Redirect> {
    app.items.tick(id, done).await?;
    Ok(back.or(&List::at()))
}

pub async fn remove(State(app): State<App>, back: Back, Remove { id }: Remove) -> Result<Redirect> {
    app.items.remove(id).await?;
    Ok(back.or(&List::at()))
}

pub async fn buy(State(app): State<App>, back: Back, _: Buy) -> Result<Redirect> {
    app.items.buy().await?;
    Ok(back.or(&List::at()))
}
