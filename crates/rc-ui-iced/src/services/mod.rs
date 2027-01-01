//! Effect executors: the only layer (besides `platform.rs`) that performs I/O.
//! Stateful effects (cancel tokens, virtual lists, watcher, native HWND bridges) are
//! dispatched by `app.rs` using the helper modules exported here.

pub mod archive;
pub mod folder_size;
pub mod fs;
pub mod icons;
pub mod persist;
pub mod search;
pub mod transfer;
