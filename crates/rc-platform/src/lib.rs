pub mod clipboard;
pub mod default_fm;
pub mod drives;
pub mod everything;
pub mod file_icons;
pub mod index_search;
pub mod sendto;
pub mod single_instance;
pub mod system;
pub mod win_shell;

pub use clipboard::{read_file_clipboard, write_file_clipboard, ClipboardFiles, ClipboardOp};
pub use default_fm::{
    is_default_file_manager, restore_default_file_manager, set_default_file_manager,
};
pub use drives::{list_drives, DriveInfo, DriveKind};
pub use everything::{EverythingClient, EverythingQueryOptions, IndexBackend, IndexedHit};
pub use file_icons::{extract_native_icon, native_icon_cache_key, NativeIconData};
pub use index_search::{detect_index_backend, search_index};
pub use sendto::{
    classify_sendto_target, create_desktop_shortcuts, launch_sendto_target, list_sendto_targets,
    sendto_folder_path, user_documents_dir, SendToKind, SendToTarget,
};
pub use single_instance::{InstanceMessage, SingleInstanceGuard};
pub use system::{
    format_system_time_local, open_default, open_terminal_at, open_url, reveal_in_system_explorer,
    trash_paths,
};
pub use win_shell::{
    bring_window_to_front, maximize_window_macos, show_file_properties, show_native_context_menu,
    show_native_context_menu_ex, show_native_sendto_menu, show_window_startup_sync,
    start_external_file_drag, start_external_file_drag_in_window, ExternalDragResult,
};

/// Strip Windows extended-length path prefixes (`\\?\` / `\\?\UNC\`) for APIs that expect
/// classic Win32 paths.
pub fn strip_extended_path_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("unsupported on this platform: {0}")]
    Unsupported(&'static str),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("trash error: {0}")]
    Trash(String),
    #[error("clipboard error: {0}")]
    Clipboard(String),
    #[error("IPC error: {0}")]
    Ipc(String),
}
