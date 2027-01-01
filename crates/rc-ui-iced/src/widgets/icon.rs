//! Bounded cache of decoded `iced::widget::image::Handle`s for OS-native file icons.
//! Handles are created once when icons arrive (never per-frame) so GPU/tiny-skia textures
//! are reused cleanly.

use std::collections::{HashMap, VecDeque};

use iced::widget::image;
use rc_platform::NativeIconData;

pub const DEFAULT_MAX_CACHED_ICONS: usize = 512;

pub struct IconCache {
    entries: HashMap<String, Option<image::Handle>>,
    order: VecDeque<String>,
    max_entries: usize,
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CACHED_ICONS)
    }
}

impl IconCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            max_entries: max_entries.max(32),
        }
    }

    pub fn get(&self, key: &str) -> Option<&image::Handle> {
        self.entries.get(key).and_then(|v| v.as_ref())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn insert_data(&mut self, key: String, data: Option<NativeIconData>) {
        let handle = data.map(|d| match d {
            NativeIconData::Png(bytes) => image::Handle::from_bytes(bytes),
            NativeIconData::Rgba {
                width,
                height,
                pixels,
            } => image::Handle::from_rgba(width, height, pixels),
        });
        if !self.entries.contains_key(&key) {
            self.order.push_back(key.clone());
        }
        self.entries.insert(key, handle);
        while self.order.len() > self.max_entries {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            }
        }
    }
}

/// Fallback glyph icon when native icon extraction is unavailable or still pending.
pub fn fallback_glyph(is_dir: bool, ext: &str) -> &'static str {
    if is_dir {
        return "📁";
    }
    match ext.to_ascii_lowercase().as_str() {
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" => "📦",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" => "🖼",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "🎬",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "🎵",
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" => "📄",
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "go" | "java" | "toml" | "json" | "yaml" => "📝",
        "exe" | "msi" | "app" | "sh" | "bat" | "ps1" => "⚙",
        _ => "📃",
    }
}
