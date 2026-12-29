use std::path::{Path, PathBuf};
use std::process::Command;

use crate::PlatformError;

pub fn trash_paths(paths: &[PathBuf]) -> Result<(), PlatformError> {
    if paths.is_empty() {
        return Ok(());
    }
    trash::delete_all(paths).map_err(|e| PlatformError::Trash(e.to_string()))
}

pub fn open_default(path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

pub fn open_terminal_at(dir: &Path, custom_terminal: Option<&str>) -> Result<(), PlatformError> {
    if let Some(cmd) = custom_terminal.filter(|s| !s.trim().is_empty()) {
        Command::new(cmd).current_dir(dir).spawn()?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        if Command::new("wt.exe")
            .args(["-d", &dir.to_string_lossy()])
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Command::new("powershell.exe").current_dir(dir).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Terminal", &dir.to_string_lossy()])
            .spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for term in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "xterm",
        ] {
            if Command::new(term).current_dir(dir).spawn().is_ok() {
                return Ok(());
            }
        }
        Err(PlatformError::Unsupported("no terminal emulator found"))
    }
}

pub fn reveal_in_system_explorer(path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        let arg = format!("/select,{}", path.to_string_lossy());
        Command::new("explorer.exe").arg(arg).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", &path.to_string_lossy()])
            .spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Command::new("xdg-open").arg(target).spawn()?;
        Ok(())
    }
}
