use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotlistItem {
    pub title: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HotlistConfig {
    pub items: Vec<HotlistItem>,
}

impl HotlistConfig {
    pub fn add(&mut self, title: impl Into<String>, path: PathBuf) {
        let title = title.into();
        if let Some(existing) = self.items.iter_mut().find(|i| i.path == path) {
            existing.title = title;
        } else {
            self.items.push(HotlistItem { title, path });
        }
    }

    pub fn remove(&mut self, index: usize) -> Option<HotlistItem> {
        if index < self.items.len() {
            Some(self.items.remove(index))
        } else {
            None
        }
    }
}
