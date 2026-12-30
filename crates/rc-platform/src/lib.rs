pub mod clipboard;
pub mod drives;
pub mod everything;
pub mod index_search;
pub mod single_instance;
pub mod system;
pub mod win_shell;

pub use clipboard::{read_file_clipboard, write_file_clipboard, ClipboardFiles, ClipboardOp};
pub use drives::{list_drives, DriveInfo, DriveKind};
pub use everything::{EverythingClient, EverythingQueryOptions, IndexBackend, IndexedHit};
pub use index_search::{detect_index_backend, search_index};
pub use single_instance::{InstanceMessage, SingleInstanceGuard};
pub use system::{
    format_system_time_local, open_default, open_terminal_at, open_url, reveal_in_system_explorer,
    trash_paths,
};
pub use win_shell::{show_file_properties, show_native_context_menu};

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
