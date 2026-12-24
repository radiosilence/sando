//! A list shared by everyone who has it open, on askamastar: what is added or
//! ticked in one window shows in every other, what is shown is in the address,
//! and all of it works with scripts turned off.

mod items;

use askamastar::{Address as _, Back, Changes, Page, RouterExt as _, get, post, view, watch};
use axum::Router;
use axum::extract::State;
use axum::response::{Redirect, Result};
use futures_util::FutureExt as _;
use items::{Item, Items};
use sando::Assets;

sando::include_config!();

#[derive(Clone)]
struct App {
    assets: Assets,
    items: Items,
}

/// The list, or only what is left of it.
#[get("/")]
struct List {
    left: bool,
}

#[post("/items")]
struct Add {
    title: String,
}

#[post("/items/{id}/tick")]
struct Tick {
    id: u32,
    done: bool,
}

#[post("/items/{id}/remove")]
struct Remove {
    id: u32,
}

#[view("list.html")]
struct ListView {
    at: List,
    canonical: String,
    stylesheet: String,
    done: usize,
    total: usize,
    items: Vec<Item>,
}

impl Page for List {
    type Cx = State<App>;
    type View = ListView;

    async fn load(&self, app: &State<App>) -> Result<ListView> {
        let mut items = app.items.all();
        let total = items.len();
        let done = items.iter().filter(|item| item.done).count();
        items.retain(|item| !(self.left && item.done));
        Ok(ListView {
            at: self.clone(),
            canonical: format!("{ORIGIN}/"),
            stylesheet: app.assets.href("style.css"),
            done,
            total,
            items,
        })
    }

    fn changes(&self, app: &State<App>) -> Changes {
        watch(app.items.changed())
    }
}

async fn add(State(app): State<App>, back: Back, Add { title }: Add) -> Redirect {
    app.items.add(title.trim());
    back.or(&List::at())
}

async fn tick(State(app): State<App>, back: Back, Tick { id, done }: Tick) -> Redirect {
    app.items.tick(id, done);
    back.or(&List::at())
}

async fn remove(State(app): State<App>, back: Back, Remove { id }: Remove) -> Redirect {
    app.items.remove(id);
    back.or(&List::at())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let app = App {
        assets: Assets::load(EMBEDDED)?,
        items: Items::default(),
    };
    // The streams of open pages end with the app, which would otherwise wait
    // for as long as somebody has one open.
    let stopping = shutdown().shared();
    let router = Router::new()
        .page::<List>()
        .handle(add)
        .handle(tick)
        .handle(remove)
        .datastar()
        .open_until(stopping.clone())
        .route("/healthz", axum::routing::get(|| async { "ok" }))
        .fallback_service(app.assets.service())
        .with_state(app);

    axum::serve(sando::listener().await?, router)
        .with_graceful_shutdown(stopping)
        .await?;
    Ok(())
}

/// SIGINT or SIGTERM: nothing installs a default handler for PID 1 in a
/// container, so an ignored SIGTERM makes every rollout wait out its grace
/// period.
async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("installing a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
