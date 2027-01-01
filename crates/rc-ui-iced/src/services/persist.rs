//! Atomic TOML persistence for config, hotlist, keymap, and tabs.

use rc_core::{
    atomic_write_toml, AppConfig, HotlistConfig, KeymapConfig, PersistedTabs, PortablePaths,
};

pub async fn persist_all(
    paths: PortablePaths,
    config: AppConfig,
    hotlist: HotlistConfig,
    keymap: KeymapConfig,
    tabs: PersistedTabs,
) -> Result<(), String> {
    super::fs::blocking(move || {
        paths.ensure_dirs().map_err(|e| e.to_string())?;
        atomic_write_toml(&paths.config_file(), &config).map_err(|e| e.to_string())?;
        atomic_write_toml(&paths.hotlist_file(), &hotlist).map_err(|e| e.to_string())?;
        atomic_write_toml(&paths.keymap_file(), &keymap).map_err(|e| e.to_string())?;
        atomic_write_toml(&paths.tabs_file(), &tabs).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await?
}
