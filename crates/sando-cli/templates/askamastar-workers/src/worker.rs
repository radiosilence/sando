//! The site as a Cloudflare Worker. All of it runs in one Durable Object, so
//! every request finds the same list, and a change is told to every open page.

use axum::Router;
use sando::Assets;
use tower_service::Service as _;
use worker::{
    Context, DurableObject, Env, HttpRequest, Request, Response, Result, State, durable_object,
    event, wasm_bindgen,
};

use crate::items::Items;
use crate::{App, EMBEDDED, router};

#[durable_object]
pub struct Site {
    router: Router,
}

impl DurableObject for Site {
    fn new(state: State, _: Env) -> Self {
        let app = App {
            assets: Assets::load(EMBEDDED).expect("sdo build names the assets"),
            items: Items::open(state.storage().sql()).expect("the table is made"),
        };
        Self {
            router: router(app),
        }
    }

    async fn fetch(&self, request: Request) -> Result<Response> {
        let request: HttpRequest = request.try_into()?;
        self.router.clone().call(request).await?.try_into()
    }
}

/// What Cloudflare calls, wherever the request came in: it passes it to the
/// object.
#[event(fetch)]
async fn fetch(request: Request, env: Env, _: Context) -> Result<Response> {
    let site = env
        .durable_object("SITE")?
        .id_from_name("site")?
        .get_stub()?;
    site.fetch_with_request(request).await
}
