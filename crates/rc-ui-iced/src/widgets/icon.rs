//! Bounded LRU cache of decoded `iced::widget::image::Handle`s for OS-native file icons.
//! Handles are created once when icons arrive (never per-frame) so GPU/tiny-skia textures
//! are reused cleanly.

use std::collections::{HashMap, VecDeque};

use iced::widget::{image, svg};
use iced::{Color, Length};
use rc_platform::NativeIconData;
use rc_vfs::FileEntry;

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

    /// Fetch an icon and mark it most-recently-used.
    pub fn get_lru(&mut self, key: &str) -> Option<&image::Handle> {
        if self.entries.contains_key(key) {
            self.touch(key);
        }
        self.entries.get(key).and_then(|v| v.as_ref())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.to_string());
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
        if self.entries.contains_key(&key) {
            self.touch(&key);
        } else {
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

/// Exact Lucide icon set vendored from `gpui-kit-assets` so `rc-ui-iced` renders
/// the identical vector icons used by the GPUI frontend with zero `gpui` dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconName {
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ChartPie,
    Check,
    ChevronRight,
    Clipboard,
    ClipboardCopy,
    ClipboardPaste,
    Clock,
    Columns2,
    Copy,
    CopyPlus,
    Ellipsis,
    ExternalLink,
    Eye,
    File,
    FileArchive,
    FileCode,
    FileImage,
    FileMusic,
    FilePlus,
    FileText,
    Folder,
    FolderOpen,
    FolderPlus,
    HardDrive,
    Info,
    ListFilter,
    LocateFixed,
    Lock,
    LockOpen,
    Palette,
    PanelLeft,
    PanelRight,
    Pencil,
    Plus,
    RefreshCw,
    RotateCcw,
    Scissors,
    Search,
    Settings,
    SquareTerminal,
    Star,
    Trash,
    TriangleAlert,
    X,
    Zap,
}

impl IconName {
    pub const fn svg_bytes(self) -> &'static [u8] {
        match self {
            IconName::ArrowLeft => include_bytes!("../../assets/icons/arrow-left.svg"),
            IconName::ArrowRight => include_bytes!("../../assets/icons/arrow-right.svg"),
            IconName::ArrowUp => include_bytes!("../../assets/icons/arrow-up.svg"),
            IconName::ChartPie => include_bytes!("../../assets/icons/chart-pie.svg"),
            IconName::Check => include_bytes!("../../assets/icons/check.svg"),
            IconName::ChevronRight => include_bytes!("../../assets/icons/chevron-right.svg"),
            IconName::Clipboard => include_bytes!("../../assets/icons/clipboard.svg"),
            IconName::ClipboardCopy => include_bytes!("../../assets/icons/clipboard-copy.svg"),
            IconName::ClipboardPaste => include_bytes!("../../assets/icons/clipboard-paste.svg"),
            IconName::Clock => include_bytes!("../../assets/icons/clock.svg"),
            IconName::Columns2 => include_bytes!("../../assets/icons/columns-2.svg"),
            IconName::Copy => include_bytes!("../../assets/icons/copy.svg"),
            IconName::CopyPlus => include_bytes!("../../assets/icons/copy-plus.svg"),
            IconName::Ellipsis => include_bytes!("../../assets/icons/ellipsis.svg"),
            IconName::ExternalLink => include_bytes!("../../assets/icons/external-link.svg"),
            IconName::Eye => include_bytes!("../../assets/icons/eye.svg"),
            IconName::File => include_bytes!("../../assets/icons/file.svg"),
            IconName::FileArchive => include_bytes!("../../assets/icons/file-archive.svg"),
            IconName::FileCode => include_bytes!("../../assets/icons/file-code.svg"),
            IconName::FileImage => include_bytes!("../../assets/icons/file-image.svg"),
            IconName::FileMusic => include_bytes!("../../assets/icons/file-music.svg"),
            IconName::FilePlus => include_bytes!("../../assets/icons/file-plus.svg"),
            IconName::FileText => include_bytes!("../../assets/icons/file-text.svg"),
            IconName::Folder => include_bytes!("../../assets/icons/folder.svg"),
            IconName::FolderOpen => include_bytes!("../../assets/icons/folder-open.svg"),
            IconName::FolderPlus => include_bytes!("../../assets/icons/folder-plus.svg"),
            IconName::HardDrive => include_bytes!("../../assets/icons/hard-drive.svg"),
            IconName::Info => include_bytes!("../../assets/icons/info.svg"),
            IconName::ListFilter => include_bytes!("../../assets/icons/list-filter.svg"),
            IconName::LocateFixed => include_bytes!("../../assets/icons/locate-fixed.svg"),
            IconName::Lock => include_bytes!("../../assets/icons/lock.svg"),
            IconName::LockOpen => include_bytes!("../../assets/icons/lock-open.svg"),
            IconName::Palette => include_bytes!("../../assets/icons/palette.svg"),
            IconName::PanelLeft => include_bytes!("../../assets/icons/panel-left.svg"),
            IconName::PanelRight => include_bytes!("../../assets/icons/panel-right.svg"),
            IconName::Pencil => include_bytes!("../../assets/icons/pencil.svg"),
            IconName::Plus => include_bytes!("../../assets/icons/plus.svg"),
            IconName::RefreshCw => include_bytes!("../../assets/icons/refresh-cw.svg"),
            IconName::RotateCcw => include_bytes!("../../assets/icons/rotate-ccw.svg"),
            IconName::Scissors => include_bytes!("../../assets/icons/scissors.svg"),
            IconName::Search => include_bytes!("../../assets/icons/search.svg"),
            IconName::Settings => include_bytes!("../../assets/icons/settings.svg"),
            IconName::SquareTerminal => include_bytes!("../../assets/icons/square-terminal.svg"),
            IconName::Star => include_bytes!("../../assets/icons/star.svg"),
            IconName::Trash => include_bytes!("../../assets/icons/trash.svg"),
            IconName::TriangleAlert => include_bytes!("../../assets/icons/triangle-alert.svg"),
            IconName::X => include_bytes!("../../assets/icons/x.svg"),
            IconName::Zap => include_bytes!("../../assets/icons/zap.svg"),
        }
    }
}

/// Render a tinted Lucide vector icon at exact pixel size.
pub fn svg_icon<'a>(name: IconName, size: f32, color: Color) -> svg::Svg<'a> {
    svg(svg::Handle::from_memory(name.svg_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

/// 1:1 mirror of GPUI `rc-ui/src/pane_view.rs::entry_icon_name`.
pub fn entry_icon_name(entry: &FileEntry) -> IconName {
    if entry.is_dir() {
        return IconName::Folder;
    }
    match entry.extension.to_ascii_lowercase().as_str() {
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "go" | "java"
        | "json" | "toml" | "yaml" | "yml" | "html" | "css" | "sh" | "ps1" | "bat" | "sql"
        | "xml" | "ini" | "cfg" => IconName::FileCode,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tiff" | "avif" => {
            IconName::FileImage
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" => IconName::FileArchive,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => IconName::FileMusic,
        "txt" | "md" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv" | "log" => {
            IconName::FileText
        }
        _ => IconName::File,
    }
}

/// Fallback glyph icon when native icon extraction is unavailable or still pending.
#[allow(dead_code)]
pub fn fallback_glyph(is_dir: bool, ext: &str) -> &'static str {
    if is_dir {
        return "▸";
    }
    match ext.to_ascii_lowercase().as_str() {
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" => "▣",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" => "◇",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "▶",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => "♪",
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" => "≡",
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "go" | "java" | "toml" | "json" | "yaml" => "#",
        "exe" | "msi" | "app" | "sh" | "bat" | "ps1" => "*",
        _ => "·",
    }
}
