//! Where the list is kept on Cloudflare, and who is told when it changes. It is
//! in the SQLite of the Durable Object that the site runs in, so it stays when
//! the object is stopped. `items.rs` is the same in memory, for `sdo dev`.

use askamastar::{Changes, Topics};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Deserializer};
use worker::{SqlStorage, SqlStorageValue, console_error};

#[derive(Clone, Deserialize)]
pub struct Item {
    pub id: u32,
    pub title: String,
    #[serde(deserialize_with = "flag")]
    pub done: bool,
}

/// SQLite has no booleans.
fn flag<'de, D: Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    u8::deserialize(value).map(|value| value != 0)
}

#[derive(Deserialize)]
struct Bought {
    count: u32,
}

/// What a page can follow.
#[derive(Hash)]
enum Topic {
    List,
}

#[derive(Clone)]
pub struct Items {
    sql: SqlStorage,
    topics: Topics<Topic>,
}

impl Items {
    pub fn open(sql: SqlStorage) -> worker::Result<Self> {
        sql.exec(
            "CREATE TABLE IF NOT EXISTS items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0
            )",
            None,
        )?;
        sql.exec(
            "CREATE TABLE IF NOT EXISTS bought (count INTEGER NOT NULL)",
            None,
        )?;
        sql.exec(
            "INSERT INTO bought SELECT 0 WHERE NOT EXISTS (SELECT * FROM bought)",
            None,
        )?;
        Ok(Self {
            sql,
            topics: Topics::default(),
        })
    }

    pub async fn all(&self) -> Result<Vec<Item>, Error> {
        let rows = self
            .sql
            .exec("SELECT id, title, done FROM items ORDER BY id", None)?;
        Ok(rows.to_array()?)
    }

    /// How many things have been bought.
    pub async fn bought(&self) -> Result<u32, Error> {
        let row: Bought = self.sql.exec("SELECT count FROM bought", None)?.one()?;
        Ok(row.count)
    }

    /// Every change to the list, for a page that shows it.
    pub fn changes(&self) -> Changes {
        self.topics.follow([Topic::List])
    }

    pub async fn add(&self, title: &str) -> Result<(), Error> {
        self.write("INSERT INTO items (title) VALUES (?)", vec![title.into()])
    }

    pub async fn tick(&self, id: u32, done: bool) -> Result<(), Error> {
        let values = vec![i32::from(done).into(), i64::from(id).into()];
        self.write("UPDATE items SET done = ? WHERE id = ?", values)
    }

    pub async fn remove(&self, id: u32) -> Result<(), Error> {
        self.write("DELETE FROM items WHERE id = ?", vec![i64::from(id).into()])
    }

    /// Takes what is done off the list, counting each thing once however many
    /// ask for it: the object does one thing at a time, and nothing is awaited
    /// between the two.
    pub async fn buy(&self) -> Result<(), Error> {
        self.sql.exec(
            "UPDATE bought SET count = count + (SELECT COUNT(*) FROM items WHERE done)",
            None,
        )?;
        self.write("DELETE FROM items WHERE done", Vec::new())
    }

    /// Pages are told once the change is made, and read the list again.
    fn write(&self, sql: &str, values: Vec<SqlStorageValue>) -> Result<(), Error> {
        self.sql.exec(sql, values)?;
        self.topics.changed([Topic::List]);
        Ok(())
    }
}

/// What went wrong is logged, and the browser is told only that something did.
pub struct Error(worker::Error);

impl From<worker::Error> for Error {
    fn from(error: worker::Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        console_error!("the list: {}", self.0);
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    }
}
