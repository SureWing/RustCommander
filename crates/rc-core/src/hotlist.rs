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
    fn normalized_key(path: &std::path::Path) -> String {
        let s = path.to_string_lossy();
        #[cfg(windows)]
        {
            s.replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase()
        }
        #[cfg(not(windows))]
        {
            let trimmed = s.trim_end_matches('/');
            if trimmed.is_empty() {
                "/".to_string()
            } else {
                trimmed.to_string()
            }
        }
    }

    pub fn add(&mut self, title: impl Into<String>, path: PathBuf) {
        let title = title.into();
        let key = Self::normalized_key(&path);
        if let Some(existing) = self
            .items
            .iter_mut()
            .find(|i| Self::normalized_key(&i.path) == key)
        {
            existing.title = title;
            existing.path = path;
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
