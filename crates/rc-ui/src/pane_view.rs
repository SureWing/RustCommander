use std::path::{Component, PathBuf};
use std::sync::{Arc, RwLock};

use gpui::{
    div, prelude::*, px, rgb, App, Context, MouseButton, Pixels, Point, SharedString, Window,
};
use gpui_kit_assets::IconName;
use rc_core::{t, Locale, PaneId, TabId, TabLockMode, TextKey};
use rc_vfs::{FileEntry, VfsPath};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragVisualMode {
    Copy,
    Move,
    Menu,
    #[default]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DragFeedbackState {
    pub mode: DragVisualMode,
    pub target_label: Option<String>,
    pub same_pane: bool,
}

/// Payload carried during intra-app dual-pane drag-and-drop.
#[derive(Debug, Clone)]
pub struct FileDragPayload {
    pub source_pane: PaneId,
    pub paths: Vec<PathBuf>,
    pub button: MouseButton,
    pub locale: Locale,
    pub feedback: Arc<RwLock<DragFeedbackState>>,
}

impl Render for FileDragPayload {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.paths.len();
        let label = if count == 1 {
            self.paths[0]
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "1 item".to_string())
        } else if self.locale == Locale::ZhCn {
            format!("{count} 项")
        } else {
            format!("{count} items")
        };

        let fb = self
            .feedback
            .read()
            .ok()
            .map(|g| g.clone())
            .unwrap_or_default();
        let (border_hex, badge_bg_hex, badge_text) = match fb.mode {
            DragVisualMode::Copy => (
                0x3fb950u32,
                0x238636u32,
                Some(t(self.locale, TextKey::DragCopy)),
            ),
            DragVisualMode::Move => (
                0xf0883eu32,
                0xc66a18u32,
                Some(t(self.locale, TextKey::DragMove)),
            ),
            DragVisualMode::Menu => (
                0x4c8dffu32,
                0x2563ebu32,
                Some(t(self.locale, TextKey::DragMenu)),
            ),
            DragVisualMode::None => (0x5a6375u32, 0x3b4252u32, None),
        };

        let hint = if fb.mode == DragVisualMode::Move && fb.same_pane {
            Some(t(self.locale, TextKey::DragHintCtrlCopy))
        } else if fb.mode == DragVisualMode::Copy && !fb.same_pane {
            Some(t(self.locale, TextKey::DragHintShiftMove))
        } else {
            None
        };

        let bottom_row =
            if let Some(target) = fb.target_label.filter(|_| fb.mode != DragVisualMode::None) {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0xd8dee9))
                            .child(SharedString::from(format!("→ {target}"))),
                    )
                    .when_some(hint, |d, h| {
                        d.child(div().text_size(px(10.5)).text_color(rgb(0x9aa5b8)).child(h))
                    })
            } else {
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(0x9aa5b8))
                    .child(t(self.locale, TextKey::DragHintPickTarget))
            };

        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(rgb(0x1b2029))
            .border_2()
            .border_color(rgb(border_hex))
            .shadow_md()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(badge_text, |d, bt| {
                        d.child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(rgb(badge_bg_hex))
                                .text_size(px(11.5))
                                .text_color(rgb(0xffffff))
                                .child(bt),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(0xf0f4f8))
                            .child(SharedString::from(label)),
                    ),
            )
            .child(bottom_row)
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
    if matches!(vfs, VfsPath::Drives) {
        return Vec::new();
    }
    let Some(path) = vfs.as_local() else {
        return vec![(vfs.display_path(), PathBuf::new())];
    };
    let mut segs: Vec<(String, PathBuf)> = Vec::new();
    let mut acc = PathBuf::new();
    let mut pending_prefix: Option<String> = None;
    for comp in path.components() {
        acc.push(comp.as_os_str());
        match comp {
            Component::Prefix(p) => {
                pending_prefix = Some(p.as_os_str().to_string_lossy().into_owned());
            }
            Component::RootDir => {
                let root = comp.as_os_str().to_string_lossy().into_owned();
                let label = match pending_prefix.take() {
                    Some(prefix) => format!("{prefix}{root}"),
                    None => root,
                };
                if !label.is_empty() {
                    segs.push((label, acc.clone()));
                }
            }
            _ => {
                if let Some(prefix) = pending_prefix.take() {
                    segs.push((prefix, acc.clone()));
                }
                let label = comp.as_os_str().to_string_lossy().into_owned();
                if !label.is_empty() {
                    segs.push((label, acc.clone()));
                }
            }
        }
    }
    if let Some(prefix) = pending_prefix.take() {
        segs.push((prefix, acc));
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
