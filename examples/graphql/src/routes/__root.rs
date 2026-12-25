//! What every page has around it, how it asks for what it shows, and what is
//! shown where there is no page.

mod _listed;

use askamastar::{Address, instead, view};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response, Result};
use cynic::QueryBuilder;
use serde::{Serialize, de::DeserializeOwned};
use tower::ServiceExt as _;

use super::about::About;
use super::index::Home;
use super::search::Search;
use crate::{ORIGIN, Shop};

pub use _listed::Listed;

/// What `templates/__root/layout.html` is drawn with.
pub struct Layout {
    /// The page's address with the origin. What is shown in place of a page has
    /// none.
    pub canonical: Option<String>,
    pub icon: String,
    pub nav: Nav,
    pub stylesheet: String,
}

/// The links at the top of every page.
#[view("__root/nav.html")]
pub struct Nav;

/// What is shown in place of a page.
#[view("__root/instead.html")]
struct Instead {
    layout: Layout,
    title: &'static str,
    text: &'static str,
}

impl Layout {
    pub fn of(page: &impl Address, shop: &Shop) -> Self {
        Self {
            canonical: Some(format!("{ORIGIN}{page}")),
            ..Self::alone(shop)
        }
    }

    fn alone(shop: &Shop) -> Self {
        Self {
            canonical: None,
            icon: shop.assets.href("mark.svg"),
            nav: Nav,
            stylesheet: shop.assets.href("style.css"),
        }
    }
}

impl Shop {
    /// What the API answers a page. Where it does not, the page fails with one
    /// that says so.
    pub async fn ask<Answer, Variables>(&self, variables: Variables) -> Result<Answer>
    where
        Answer: QueryBuilder<Variables> + DeserializeOwned + 'static,
        Variables: Serialize,
    {
        let answer = self.api.ask(variables).await;
        answer.map_err(|error| {
            eprintln!("the API: {error:#}");
            let view = Instead {
                layout: Layout::alone(self),
                title: "Our books cannot be shown",
                text: "Something is wrong at our end. Please try again in a few minutes.",
            };
            instead(StatusCode::SERVICE_UNAVAILABLE, view).into()
        })
    }

    /// What a page fails with when what it is about is not there.
    pub fn missing(&self) -> impl IntoResponse {
        let view = Instead {
            layout: Layout::alone(self),
            title: "Not found",
            text: "There is nothing at this address.",
        };
        instead(StatusCode::NOT_FOUND, view)
    }
}

/// What answers for an address that no page has: an asset, or that there is
/// nothing.
pub async fn elsewhere(State(shop): State<Shop>, request: Request) -> Response {
    let Ok(asset) = shop.assets.service().oneshot(request).await;
    if asset.status() == StatusCode::NOT_FOUND {
        shop.missing().into_response()
    } else {
        asset.into_response()
    }
}
