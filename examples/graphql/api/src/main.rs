//! Serves the pretend API, or with `schema` as its argument writes its schema.

use tokio::net::TcpListener;

use graphql_example_api::{router, schema};

/// Where the site looks for it, unless it is told of another.
const AT: &str = "127.0.0.1:4000";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("schema") {
        print!("{}", schema().sdl());
        return Ok(());
    }
    axum::serve(TcpListener::bind(AT).await?, router()).await?;
    Ok(())
}
