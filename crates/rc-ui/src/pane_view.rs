use std::path::PathBuf;

use gpui::{
    div, prelude::*, px, rgb, App, Context, MouseButton, Pixels, Point, SharedString, Window,
};
use gpui_kit_assets::IconName;
use rc_core::{PaneId, TabId, TabLockMode};
use rc_vfs::{FileEntry, VfsPath};

/// Payload carried during intra-app dual-pane drag-and-drop.
#[derive(Debug, Clone)]
pub struct FileDragPayload {
    pub source_pane: PaneId,
    pub paths: Vec<PathBuf>,
    pub button: MouseButton,
}

impl Render for FileDragPayload {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.paths.len();
        let label = if count == 1 {
            self.paths[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "1 item".to_string())
        } else {
            format!("{count} items")
        };
        div()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(rgb(0x264166))
            .border_1()
            .border_color(rgb(0x4c8dff))
            .text_size(px(12.0))
            .text_color(rgb(0xe6e9ef))
            .child(SharedString::from(label))
    }
}

/// Pointer tracking state for resolving left-drag files vs. marquee vs. right-drag menu.
#[derive(Debug, Clone)]
pub enum PointerGesture {
    Idle,
    PressedLeftItem {
        origin: Point<Pixels>,
        path: PathBuf,
    },
    PressedLeftEmpty {
        origin: Point<Pixels>,
    },
    Marquee {
        origin: Point<Pixels>,
        current: Point<Pixels>,
    },
    PressedRight {
        origin: Point<Pixels>,
        path: Option<PathBuf>,
    },
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", b / GB)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", b / MB)
    } else if bytes >= 1024 {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Format `SystemTime` as `YYYY-MM-DD HH:MM` (UTC) using Howard Hinnant's civil-from-days formula.
pub fn format_modified(time: Option<std::time::SystemTime>) -> String {
    let Some(t) = time else {
        return "-".to_string();
    };
    let secs = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return "-".to_string(),
    };
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3600;
    let min = (day_secs % 3600) / 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}")
}

pub fn tab_lock_badge(mode: TabLockMode) -> &'static str {
    match mode {
        TabLockMode::Unlocked => "",
        TabLockMode::Locked => "[L] ",
        TabLockMode::LockedAllowDirChange => "[L*] ",
    }
}

pub fn breadcrumb_segments(vfs: &VfsPath) -> Vec<(String, PathBuf)> {
    let Some(path) = vfs.as_local() else {
        return vec![(vfs.display_path(), PathBuf::new())];
    };
    let mut segs = Vec::new();
    let mut acc = PathBuf::new();
    for comp in path.components() {
        acc.push(comp.as_os_str());
        let label = comp.as_os_str().to_string_lossy().into_owned();
        if !label.is_empty() {
            segs.push((label, acc.clone()));
        }
    }
    if segs.is_empty() {
        segs.push((path.to_string_lossy().into_owned(), path.to_path_buf()));
    }
    segs
}

/// Marker struct identifying a tab header drop zone.
#[derive(Debug, Clone, Copy)]
pub struct TabDropZone {
    pub pane: PaneId,
    pub tab_id: TabId,
}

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

pub fn init_pane_helpers(_cx: &mut App) {}
