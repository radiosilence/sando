//! The list itself, which knows nothing of the web. It is in memory, so it
//! begins again whenever the app does.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch::{Receiver, Sender};

#[derive(Clone)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub done: bool,
}

#[derive(Clone)]
pub struct Items {
    all: Arc<Mutex<Vec<Item>>>,
    /// Sent to at every change.
    changed: Sender<()>,
}

impl Default for Items {
    fn default() -> Self {
        let items = Self {
            all: Arc::default(),
            changed: Sender::default(),
        };
        for title in ["Bread", "Milk", "Washing-up liquid"] {
            items.add(title);
        }
        items
    }
}

impl Items {
    pub fn all(&self) -> Vec<Item> {
        self.lock().clone()
    }

    pub fn changed(&self) -> Receiver<()> {
        self.changed.subscribe()
    }

    pub fn add(&self, title: &str) {
        if title.is_empty() {
            return;
        }
        self.change(|items| {
            items.push(Item {
                id: items.last().map_or(1, |last| last.id + 1),
                title: title.to_owned(),
                done: false,
            });
        });
    }

    pub fn tick(&self, id: u32, done: bool) {
        self.change(|items| {
            if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                item.done = done;
            }
        });
    }

    pub fn remove(&self, id: u32) {
        self.change(|items| items.retain(|item| item.id != id));
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Item>)) {
        change(&mut self.lock());
        self.changed.send_replace(());
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Item>> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
