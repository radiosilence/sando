//! Where the list is kept, and who is told when it changes. It is in memory,
//! so it begins again whenever the app does.
//!
//! Every read and write is here, async and able to fail as a database's are,
//! so keeping the list elsewhere changes this file and what opens it.

use std::convert::Infallible;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use askamastar::{Changes, Topics};

#[derive(Clone)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub done: bool,
}

/// What a page can follow.
#[derive(Hash)]
enum Topic {
    List,
}

#[derive(Clone)]
pub struct Items {
    all: Arc<Mutex<Vec<Item>>>,
    topics: Topics<Topic>,
}

impl Items {
    pub async fn open() -> Result<Self, Infallible> {
        let items = Self {
            all: Arc::default(),
            topics: Topics::default(),
        };
        for title in ["Bread", "Milk", "Washing-up liquid"] {
            items.add(title).await?;
        }
        Ok(items)
    }

    pub async fn all(&self) -> Result<Vec<Item>, Infallible> {
        Ok(self.lock().clone())
    }

    /// Every change to the list, for a page that shows it.
    pub fn changes(&self) -> Changes {
        self.topics.follow([Topic::List])
    }

    pub async fn add(&self, title: &str) -> Result<(), Infallible> {
        self.change(|items| {
            items.push(Item {
                id: items.last().map_or(1, |last| last.id + 1),
                title: title.to_owned(),
                done: false,
            });
        });
        Ok(())
    }

    pub async fn tick(&self, id: u32, done: bool) -> Result<(), Infallible> {
        self.change(|items| {
            if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                item.done = done;
            }
        });
        Ok(())
    }

    pub async fn remove(&self, id: u32) -> Result<(), Infallible> {
        self.change(|items| items.retain(|item| item.id != id));
        Ok(())
    }

    /// Pages are told once the change is made, and read the list again.
    fn change(&self, change: impl FnOnce(&mut Vec<Item>)) {
        change(&mut self.lock());
        self.topics.changed([Topic::List]);
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Item>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
