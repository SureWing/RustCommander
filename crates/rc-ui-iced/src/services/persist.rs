//! Serialized atomic TOML persistence for config, hotlist, keymap, and tabs.
//!
//! Uses a process-wide async mutex so overlapping saves never race on `.bak` files
//! or allow an older snapshot to overwrite a newer one.

use std::sync::OnceLock;

use rc_core::{
    atomic_write_toml, AppConfig, HotlistConfig, KeymapConfig, PersistedTabs, PortablePaths,
};
use tokio::sync::Mutex;

static PERSIST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn persist_lock() -> &'static Mutex<()> {
    PERSIST_LOCK.get_or_init(|| Mutex::new(()))
}

pub async fn persist_all(
    paths: PortablePaths,
    config: AppConfig,
    hotlist: HotlistConfig,
    keymap: KeymapConfig,
    tabs: PersistedTabs,
) -> Result<(), String> {
    let _guard = persist_lock().lock().await;
    super::fs::blocking(move || {
        paths.ensure_dirs().map_err(|e| e.to_string())?;
        let mut errs = Vec::new();
        if let Err(e) = atomic_write_toml(&paths.config_file(), &config) {
            errs.push(format!("config: {e}"));
        }
        if let Err(e) = atomic_write_toml(&paths.hotlist_file(), &hotlist) {
            errs.push(format!("hotlist: {e}"));
        }
        if let Err(e) = atomic_write_toml(&paths.keymap_file(), &keymap) {
            errs.push(format!("keymap: {e}"));
        }
        if let Err(e) = atomic_write_toml(&paths.tabs_file(), &tabs) {
            errs.push(format!("tabs: {e}"));
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join("; "))
        }
    })
    .await?
}
