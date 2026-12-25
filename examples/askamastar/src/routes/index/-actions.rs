//! What the list's forms do.

use askamastar::{Back, post};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Redirect, Result};

use super::List;
use crate::App;

/// The most characters in a title. The browser is told as well, but anything can
/// be sent.
pub const LONGEST: usize = 100;

#[post("/items")]
pub struct Add {
    title: String,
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

#[post("/items/{id}/tick")]
pub struct Tick {
    id: u32,
    done: bool,
}

pub async fn tick(State(app): State<App>, back: Back, Tick { id, done }: Tick) -> Result<Redirect> {
    app.items.tick(id, done).await?;
    Ok(back.or(&List::at()))
}

#[post("/items/{id}/remove")]
pub struct Remove {
    id: u32,
}

pub async fn remove(State(app): State<App>, back: Back, Remove { id }: Remove) -> Result<Redirect> {
    app.items.remove(id).await?;
    Ok(back.or(&List::at()))
}

/// Takes what is ticked off the list, and adds it to what has been bought.
#[post("/bought")]
pub struct Buy;

pub async fn buy(State(app): State<App>, back: Back, _: Buy) -> Result<Redirect> {
    app.items.buy().await?;
    Ok(back.or(&List::at()))
}
