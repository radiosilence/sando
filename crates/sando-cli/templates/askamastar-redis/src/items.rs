//! Where the list is kept, and who is told when it changes. It is in a Redis
//! or a Valkey, so every process that serves the site has the same list, and
//! each tells its own open pages of what the others change.
//!
//! Every read and write is here, so keeping the list elsewhere changes this
//! file and what opens it.

use std::collections::{HashMap, HashSet};

use askamastar::{Changes, Topics};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use redis::aio::ConnectionManager;
use redis::{AsyncCommands as _, Client, RedisError};
use serde::Serialize;

/// What the processes tell each other through.
const CHANNEL: &str = "askamastar-example";
/// Each item's title, by its id.
const TITLES: &str = "askamastar-example:titles";
/// The ids of those that are done.
const DONE: &str = "askamastar-example:done";
/// The last id given.
const LAST: &str = "askamastar-example:last";

/// How many things have been bought.
const BOUGHT: &str = "askamastar-example:bought";

/// Marks an item as done if it is still on the list, which somebody else may
/// have taken it off.
const TICK: &str = "if redis.call('HEXISTS', KEYS[1], ARGV[1]) == 1 \
                    then redis.call('SADD', KEYS[2], ARGV[1]) end";
/// Takes what is done off the list and counts it. Redis runs a script as one
/// step, so two processes that are asked at once count nothing twice.
const BUY: &str = "for _, id in ipairs(redis.call('SMEMBERS', KEYS[2])) do \
                     redis.call('INCRBY', KEYS[3], redis.call('HDEL', KEYS[1], id)) \
                   end \
                   redis.call('DEL', KEYS[2])";

#[derive(Clone)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub done: bool,
}

/// What a page can follow.
#[derive(Hash, Serialize)]
enum Topic {
    List,
}

#[derive(Clone)]
pub struct Items {
    redis: ConnectionManager,
    topics: Topics<Topic>,
}

impl Items {
    /// The list in the Redis that `REDIS_URL` names, or in the one on this
    /// machine.
    pub async fn open() -> anyhow::Result<Self> {
        let url = std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1/".to_owned());
        Ok(Self {
            redis: Client::open(url.as_str())?.get_connection_manager().await?,
            topics: Topics::redis(&url, CHANNEL).map_err(anyhow::Error::from_boxed)?,
        })
    }

    pub async fn all(&self) -> Result<Vec<Item>, Error> {
        let (titles, done): (HashMap<u32, String>, HashSet<u32>) = redis::pipe()
            .atomic()
            .hgetall(TITLES)
            .smembers(DONE)
            .query_async(&mut self.redis.clone())
            .await?;
        let mut items: Vec<_> = titles
            .into_iter()
            .map(|(id, title)| Item {
                id,
                title,
                done: done.contains(&id),
            })
            .collect();
        items.sort_unstable_by_key(|item| item.id);
        Ok(items)
    }

    /// How many things have been bought.
    pub async fn bought(&self) -> Result<u32, Error> {
        let bought: Option<u32> = self.redis.clone().get(BOUGHT).await?;
        Ok(bought.unwrap_or_default())
    }

    /// Every change to the list, for a page that shows it.
    pub fn changes(&self) -> Changes {
        self.topics.follow([Topic::List])
    }

    pub async fn add(&self, title: &str) -> Result<(), Error> {
        let mut redis = self.redis.clone();
        let id: u32 = redis.incr(LAST, 1).await?;
        let () = redis.hset(TITLES, id, title).await?;
        self.changed();
        Ok(())
    }

    pub async fn tick(&self, id: u32, done: bool) -> Result<(), Error> {
        let mut redis = self.redis.clone();
        let () = if done {
            redis::cmd("EVAL")
                .arg(TICK)
                .arg(2)
                .arg(&[TITLES, DONE])
                .arg(id)
                .query_async(&mut redis)
                .await?
        } else {
            redis.srem(DONE, id).await?
        };
        self.changed();
        Ok(())
    }

    pub async fn remove(&self, id: u32) -> Result<(), Error> {
        let () = redis::pipe()
            .atomic()
            .hdel(TITLES, id)
            .srem(DONE, id)
            .query_async(&mut self.redis.clone())
            .await?;
        self.changed();
        Ok(())
    }

    /// Takes what is done off the list, counting each thing once however many
    /// ask for it.
    pub async fn buy(&self) -> Result<(), Error> {
        let () = redis::cmd("EVAL")
            .arg(BUY)
            .arg(3)
            .arg(&[TITLES, DONE, BOUGHT])
            .query_async(&mut self.redis.clone())
            .await?;
        self.changed();
        Ok(())
    }

    /// Pages are told once the change is made, and read the list again.
    fn changed(&self) {
        self.topics.changed([Topic::List]);
    }
}

/// What went wrong is logged, and the browser is told only that something did.
#[derive(Debug)]
pub struct Error(RedisError);

impl From<RedisError> for Error {
    fn from(error: RedisError) -> Self {
        Self(error)
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        eprintln!("the list: {}", self.0);
        StatusCode::SERVICE_UNAVAILABLE.into_response()
    }
}
