//! The shop's API: GraphQL over HTTP, at an address of its own.
//!
//! What is asked is a struct, which the answer is read into. `build.rs` reads
//! `schema.graphql`, and a struct that asks for what is not in it does not
//! compile.

use std::time::Duration;

use anyhow::Context as _;
use cynic::http::ReqwestExt as _;
use cynic::{GraphQlResponse, QueryBuilder};
use serde::{Serialize, de::DeserializeOwned};

#[cynic::schema("shop")]
pub mod schema {}

/// How long a page waits for an answer.
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Api {
    client: reqwest::Client,
    url: String,
}

/// An amount of money, which the API gives in pence.
#[derive(cynic::Scalar)]
#[cynic(graphql_type = "Int")]
pub struct Pence(i32);

impl Api {
    pub fn at(url: String) -> reqwest::Result<Self> {
        let client = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Self { client, url })
    }

    /// Fails if any of the answer is missing, since a page shows all of it, and
    /// says why where the site runs. Whoever asked for the page is not told.
    pub async fn ask<Answer, Variables>(&self, variables: Variables) -> anyhow::Result<Answer>
    where
        Answer: QueryBuilder<Variables> + DeserializeOwned + 'static,
        Variables: Serialize,
    {
        let answer = self.answer(variables).await;
        answer.inspect_err(|error| eprintln!("the API: {error:#}"))
    }

    async fn answer<Answer, Variables>(&self, variables: Variables) -> anyhow::Result<Answer>
    where
        Answer: QueryBuilder<Variables> + DeserializeOwned + 'static,
        Variables: Serialize,
    {
        let request = self.client.post(&self.url);
        let answer = request.run_graphql(Answer::build(variables)).await?;
        let GraphQlResponse { data, errors } = answer;
        match errors.into_iter().flatten().next() {
            Some(error) => Err(error.into()),
            None => data.context("there is nothing in the answer"),
        }
    }
}

impl std::fmt::Display for Pence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "£{}.{:02}", self.0 / 100, self.0 % 100)
    }
}
