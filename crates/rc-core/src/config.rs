use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("TOML serialize error: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("TOML deserialize error at {path}: {source}")]
    Deserialize {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HitTestMode {
    #[default]
    NameOnly,
    FullRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SplitLayout {
    #[default]
    Vertical,
    Horizontal,
    Single,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    #[default]
    ZhCn,
    EnUs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionColumnMode {
    #[default]
    Separate,
    Combined,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub locale: Locale,
    pub split_layout: SplitLayout,
    pub hit_test_mode: HitTestMode,
    pub ext_column_mode: ExtensionColumnMode,
    pub show_hidden: bool,
    pub show_sidebar: bool,
    pub dirs_first: bool,
    pub row_height: f32,
    pub ui_font_family: String,
    pub ui_font_size: f32,
    pub list_font_family: String,
    pub list_font_size: f32,
    pub everything_instance: Option<String>,
    pub custom_terminal: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            locale: Locale::ZhCn,
            split_layout: SplitLayout::Vertical,
            hit_test_mode: HitTestMode::NameOnly,
            ext_column_mode: ExtensionColumnMode::Separate,
            show_hidden: false,
            show_sidebar: false,
            dirs_first: true,
            row_height: 26.0,
            ui_font_family: "Microsoft YaHei UI".to_string(),
            ui_font_size: 12.0,
            list_font_family: "Microsoft YaHei UI".to_string(),
            list_font_size: 13.0,
            everything_instance: None,
            custom_terminal: None,
        }
    }
}

impl AppConfig {
    pub fn clamp_metrics(&mut self) {
        self.ui_font_size = self.ui_font_size.clamp(10.0, 20.0);
        self.list_font_size = self.list_font_size.clamp(10.0, 24.0);
        self.row_height = self.row_height.clamp(18.0, 48.0);
    }
}

/// Pure portable path layout resolved relative to the executable (or `--config-dir`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortablePaths {
    pub base_dir: PathBuf,
    pub config_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl PortablePaths {
    /// Resolve portable directories. On macOS `.app` bundles, resolve to the parent of `.app`.
    pub fn resolve(exe_path: &Path, cli_override: Option<PathBuf>) -> Self {
        let base_dir = if let Some(override_dir) = cli_override {
            override_dir
        } else {
            let exe_dir = exe_path.parent().unwrap_or_else(|| Path::new("."));
            // Detect macOS bundle layout: Foo.app/Contents/MacOS/exe
            let is_macos_bundle = exe_dir.file_name().is_some_and(|n| n == "MacOS")
                && exe_dir
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|n| n == "Contents")
                && exe_dir
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::extension)
                    .is_some_and(|ext| ext == "app");
            if is_macos_bundle {
                exe_dir
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::parent)
                    .unwrap_or(exe_dir)
                    .to_path_buf()
            } else {
                exe_dir.to_path_buf()
            }
        };
        let config_dir = base_dir.join("config");
        let logs_dir = base_dir.join("logs");
        Self {
            base_dir,
            config_dir,
            logs_dir,
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn tabs_file(&self) -> PathBuf {
        self.config_dir.join("tabs.toml")
    }

    pub fn hotlist_file(&self) -> PathBuf {
        self.config_dir.join("hotlist.toml")
    }

    pub fn keymap_file(&self) -> PathBuf {
        self.config_dir.join("keymap.toml")
    }

    pub fn ensure_dirs(&self) -> Result<(), ConfigError> {
        fs::create_dir_all(&self.config_dir).map_err(|source| ConfigError::Io {
            path: self.config_dir.clone(),
            source,
        })?;
        fs::create_dir_all(&self.logs_dir).map_err(|source| ConfigError::Io {
            path: self.logs_dir.clone(),
            source,
        })?;
        Ok(())
    }
}

fn sidecar_path(path: &Path, ext: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(ext);
    path.with_file_name(name)
}

/// Atomically persist TOML via write `.tmp` -> `sync_all` -> backup existing to `.bak` -> rename.
pub fn atomic_write_toml<T: Serialize>(path: &Path, value: &T) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let serialized = toml::to_string_pretty(value)?;
    let tmp = sidecar_path(path, ".tmp");
    let bak = sidecar_path(path, ".bak");

    {
        let mut f = File::create(&tmp).map_err(|source| ConfigError::Io {
            path: tmp.clone(),
            source,
        })?;
        f.write_all(serialized.as_bytes())
            .map_err(|source| ConfigError::Io {
                path: tmp.clone(),
                source,
            })?;
        f.sync_all().map_err(|source| ConfigError::Io {
            path: tmp.clone(),
            source,
        })?;
    }

    if path.exists() {
        let _ = fs::copy(path, &bak);
    }

    // Windows refuses rename over existing files in some edge cases; remove+rename fallback is guarded by `.bak`.
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    Ok(())
}

/// Load TOML from `path`, falling back to `path.bak` on parse failure/empty file, else `T::default()`.
pub fn load_toml_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    if let Some(val) = try_load_toml(path) {
        return val;
    }
    let bak = sidecar_path(path, ".bak");
    if let Some(val) = try_load_toml(&bak) {
        tracing::warn!(?path, ?bak, "recovered configuration from backup");
        return val;
    }
    T::default()
}

fn try_load_toml<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    match toml::from_str::<T>(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!(?path, error = %e, "failed to parse TOML file");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_paths_resolves_standard_and_macos_bundle() {
        let win = Path::new("/opt/RustCommander/rust-commander.exe");
        let p = PortablePaths::resolve(win, None);
        assert_eq!(p.config_dir, PathBuf::from("/opt/RustCommander/config"));
        assert_eq!(p.logs_dir, PathBuf::from("/opt/RustCommander/logs"));

        let mac = Path::new("/Apps/RustCommander.app/Contents/MacOS/rust-commander");
        let pm = PortablePaths::resolve(mac, None);
        assert_eq!(pm.base_dir, PathBuf::from("/Apps"));
        assert_eq!(pm.config_dir, PathBuf::from("/Apps/config"));

        let ov = PortablePaths::resolve(win, Some(PathBuf::from("/custom")));
        assert_eq!(ov.base_dir, PathBuf::from("/custom"));
    }

    #[test]
    fn atomic_write_and_backup_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let mut cfg = AppConfig {
            row_height: 28.0,
            ..Default::default()
        };
        atomic_write_toml(&file, &cfg).unwrap();

        cfg.row_height = 30.0;
        atomic_write_toml(&file, &cfg).unwrap();

        // Corrupt main file; should recover previous valid value (28.0) from .bak.
        fs::write(&file, "not valid = [toml").unwrap();
        let recovered: AppConfig = load_toml_or_default(&file);
        assert_eq!(recovered.row_height, 28.0);
    }
}
