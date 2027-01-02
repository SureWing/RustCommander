use std::path::Path;

use crate::PlatformError;

/// Fallback bundle identifier, used when the running binary is not inside an
/// app bundle (e.g. during development).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_BUNDLE_ID: &str = "com.rustcommander.app";
#[cfg_attr(not(windows), allow(dead_code))]
const WIN_VERB_NAME: &str = "RustCommander";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const LINUX_DESKTOP_FILE: &str = "rust-commander.desktop";

/// Returns whether RustCommander is currently registered as the user's default folder handler.
pub fn is_default_file_manager() -> bool {
    #[cfg(windows)]
    {
        windows_impl::is_default()
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::is_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::is_default()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

/// Register RustCommander as the current user's default folder handler (no admin required).
pub fn set_default_file_manager(exe_path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::set_default(exe_path)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = exe_path;
        macos_impl::set_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::set_default(exe_path)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = exe_path;
        Err(PlatformError::Unsupported(
            "default file manager registration is unsupported on this platform",
        ))
    }
}

/// Restore the operating system's default folder handler for the current user.
pub fn restore_default_file_manager() -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::restore_default()
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::restore_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::restore_default()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err(PlatformError::Unsupported(
            "default file manager restore is unsupported on this platform",
        ))
    }
}

/// Escape an executable path for a freedesktop `.desktop` `Exec="..."` field.
/// Returns `None` if `exe_path` contains ASCII control characters.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn escape_desktop_exec_path(exe_path: &str) -> Option<String> {
    if exe_path.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut out = String::with_capacity(exe_path.len() + 4);
    for ch in exe_path.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    Some(out)
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

    use super::WIN_VERB_NAME;
    use crate::{strip_extended_path_prefix, PlatformError};

    const DIR_SHELL: &str = r"Software\Classes\Directory\shell";
    const DRIVE_SHELL: &str = r"Software\Classes\Drive\shell";

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn notify_assoc_changed() {
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                ptr::null(),
                ptr::null(),
            );
        }
    }

    fn query_default_value(subkey: &str) -> Option<String> {
        unsafe {
            let subkey_w = to_wide(subkey);
            let mut hkey: HKEY = ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey)
                != ERROR_SUCCESS
            {
                return None;
            }
            let mut buf = vec![0u16; 260];
            let mut val_type = 0u32;
            let result = loop {
                let mut byte_len = (buf.len() * 2) as u32;
                let status = RegQueryValueExW(
                    hkey,
                    ptr::null(),
                    ptr::null_mut(),
                    &mut val_type,
                    buf.as_mut_ptr() as *mut u8,
                    &mut byte_len,
                );
                if status == ERROR_MORE_DATA {
                    let needed_u16 = (byte_len as usize).div_ceil(2);
                    if needed_u16 <= buf.len() || needed_u16 > 65_536 {
                        break None;
                    }
                    buf.resize(needed_u16, 0);
                    continue;
                }
                if status != ERROR_SUCCESS || val_type != REG_SZ {
                    break None;
                }
                let u16_len = (byte_len as usize / 2).min(buf.len());
                let slice = &buf[..u16_len];
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                break Some(String::from_utf16_lossy(&slice[..end]));
            };
            RegCloseKey(hkey);
            result
        }
    }

    fn set_default_value(subkey: &str, value: &str) -> Result<(), PlatformError> {
        unsafe {
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(value);
            let mut hkey: HKEY = ptr::null_mut();
            let mut disp = 0u32;
            let st = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                ptr::null(),
                &mut hkey,
                &mut disp,
            );
            if st != ERROR_SUCCESS {
                return Err(PlatformError::Io(std::io::Error::from_raw_os_error(
                    st as i32,
                )));
            }
            let st_set = RegSetValueExW(
                hkey,
                ptr::null(),
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if st_set != ERROR_SUCCESS {
                return Err(PlatformError::Io(std::io::Error::from_raw_os_error(
                    st_set as i32,
                )));
            }
            Ok(())
        }
    }

    fn clear_default_if_ours(subkey: &str) {
        if query_default_value(subkey).as_deref() == Some(WIN_VERB_NAME) {
            unsafe {
                let subkey_w = to_wide(subkey);
                let mut hkey: HKEY = ptr::null_mut();
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey_w.as_ptr(),
                    0,
                    KEY_WRITE,
                    &mut hkey,
                ) == ERROR_SUCCESS
                {
                    let _ = RegDeleteValueW(hkey, ptr::null());
                    RegCloseKey(hkey);
                }
            }
        }
        unsafe {
            let verb_key = to_wide(&format!(r"{subkey}\{WIN_VERB_NAME}"));
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, verb_key.as_ptr());
        }
    }

    pub fn is_default() -> bool {
        [DIR_SHELL, DRIVE_SHELL].iter().all(|root| {
            query_default_value(root).as_deref() == Some(WIN_VERB_NAME)
                && query_default_value(&format!(r"{root}\{WIN_VERB_NAME}\command"))
                    .is_some_and(|cmd| !cmd.trim().is_empty())
        })
    }

    pub fn set_default(exe_path: &Path) -> Result<(), PlatformError> {
        let exe = strip_extended_path_prefix(&exe_path.to_string_lossy());
        // `%1\.` avoids `\"` escaping when Explorer passes a drive root like `C:\`.
        let cmd = format!("\"{exe}\" \"%1\\.\"");
        for root in [DIR_SHELL, DRIVE_SHELL] {
            // Write verb and command FIRST so the root default never points to a missing verb.
            set_default_value(&format!(r"{root}\{WIN_VERB_NAME}"), "Open in RustCommander")?;
            set_default_value(&format!(r"{root}\{WIN_VERB_NAME}\command"), &cmd)?;
            set_default_value(root, WIN_VERB_NAME)?;
        }
        notify_assoc_changed();
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        clear_default_if_ours(DIR_SHELL);
        clear_default_if_ours(DRIVE_SHELL);
        notify_assoc_changed();
        Ok(())
    }
}

/// Minimal extraction of `CFBundleIdentifier` from an `Info.plist`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn parse_bundle_identifier(plist: &str) -> Option<String> {
    let key_tag = "<key>CFBundleIdentifier</key>";
    let key_pos = plist.find(key_tag)?;
    let after_key = &plist[key_pos + key_tag.len()..];
    let str_open = after_key.find("<string>")?;
    let after_open = &after_key[str_open + "<string>".len()..];
    let str_close = after_open.find("</string>")?;
    let value = after_open[..str_close].trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use super::parse_bundle_identifier;
    use std::process::Command;

    use super::MACOS_BUNDLE_ID;
    use crate::PlatformError;

    /// Resolve the bundle identifier of the *running* application.
    ///
    /// The GPUI and the iced binaries ship different bundle identifiers
    /// (`com.rustcommander.app` vs `com.rustcommander.iced`), so the constant
    /// cannot be used blindly: reading it from the own `Info.plist` keeps
    /// `is_default`/`set_default` consistent with the binary that is running.
    fn bundle_id() -> String {
        if let Ok(exe) = std::env::current_exe() {
            // <app>/Contents/MacOS/<binary> -> <app>/Contents/Info.plist
            if let Some(plist) = exe
                .parent()
                .and_then(|macos| macos.parent())
                .map(|contents| contents.join("Info.plist"))
            {
                if let Ok(text) = std::fs::read_to_string(&plist) {
                    if let Some(id) = parse_bundle_identifier(&text) {
                        return id;
                    }
                }
            }
        }
        MACOS_BUNDLE_ID.to_string()
    }

    pub fn is_default() -> bool {
        let Ok(out) = Command::new("defaults")
            .args(["read", "-g", "NSFileViewer"])
            .output()
        else {
            return false;
        };
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == bundle_id()
    }

    pub fn set_default() -> Result<(), PlatformError> {
        let status = Command::new("defaults")
            .args(["write", "-g", "NSFileViewer", "-string", &bundle_id()])
            .status()?;
        if !status.success() {
            return Err(PlatformError::Io(std::io::Error::other(
                "defaults write NSFileViewer failed",
            )));
        }
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        if is_default() {
            let _ = Command::new("defaults")
                .args(["delete", "-g", "NSFileViewer"])
                .status();
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{escape_desktop_exec_path, LINUX_DESKTOP_FILE};
    use crate::PlatformError;

    fn data_home() -> Option<PathBuf> {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg);
            if !p.as_os_str().is_empty() && p.is_absolute() {
                return Some(p);
            }
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))
    }

    fn applications_dir() -> Option<PathBuf> {
        Some(data_home()?.join("applications"))
    }

    fn desktop_path() -> Option<PathBuf> {
        Some(applications_dir()?.join(LINUX_DESKTOP_FILE))
    }

    fn saved_default_path() -> Option<PathBuf> {
        Some(data_home()?.join("rust-commander-prev-fm"))
    }

    fn query_current_default() -> Option<String> {
        let out = Command::new("xdg-mime")
            .args(["query", "default", "inode/directory"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!val.is_empty()).then_some(val)
    }

    pub fn is_default() -> bool {
        query_current_default().as_deref() == Some(LINUX_DESKTOP_FILE)
    }

    pub fn set_default(exe_path: &Path) -> Result<(), PlatformError> {
        let apps_dir = applications_dir()
            .ok_or_else(|| PlatformError::Io(std::io::Error::other("HOME not set")))?;
        let exe_raw = exe_path.to_string_lossy();
        let exe = escape_desktop_exec_path(&exe_raw).ok_or_else(|| {
            PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "executable path contains control characters",
            ))
        })?;
        // Remember the user's previous default file manager so restore_default can put it back.
        if let Some(prev_file) = saved_default_path() {
            if let Some(current) = query_current_default() {
                if current != LINUX_DESKTOP_FILE {
                    let _ = fs::write(prev_file, current);
                }
            }
        }
        fs::create_dir_all(&apps_dir)?;
        let path = apps_dir.join(LINUX_DESKTOP_FILE);
        let desktop_entry = format!(
            "[Desktop Entry]\n\
Type=Application\n\
Name=RustCommander\n\
Comment=Dual-pane file manager\n\
Exec=\"{exe}\" %f\n\
Terminal=false\n\
Categories=System;FileManager;\n\
MimeType=inode/directory;\n"
        );
        fs::write(&path, desktop_entry)?;
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status();
        let status = Command::new("xdg-mime")
            .args(["default", LINUX_DESKTOP_FILE, "inode/directory"])
            .status()?;
        if !status.success() {
            return Err(PlatformError::Io(std::io::Error::other(
                "xdg-mime default failed",
            )));
        }
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        if let Some(path) = desktop_path() {
            let _ = fs::remove_file(path);
        }
        let mut restored = false;
        if let Some(prev_file) = saved_default_path() {
            if let Ok(prev) = fs::read_to_string(&prev_file) {
                let candidate = prev.trim();
                if !candidate.is_empty()
                    && candidate != LINUX_DESKTOP_FILE
                    && Command::new("xdg-mime")
                        .args(["default", candidate, "inode/directory"])
                        .status()
                        .is_ok_and(|s| s.success())
                {
                    restored = true;
                }
            }
            let _ = fs::remove_file(prev_file);
        }
        if !restored {
            for candidate in [
                "org.gnome.Nautilus.desktop",
                "org.kde.dolphin.desktop",
                "thunar.desktop",
                "nemo.desktop",
                "pcmanfm.desktop",
            ] {
                let exists = Path::new("/usr/share/applications")
                    .join(candidate)
                    .exists();
                if exists {
                    let _ = Command::new("xdg-mime")
                        .args(["default", candidate, "inode/directory"])
                        .status();
                    break;
                }
            }
        }
        if let Some(dir) = applications_dir() {
            let _ = Command::new("update-desktop-database").arg(dir).status();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{escape_desktop_exec_path, parse_bundle_identifier};

    #[test]
    fn desktop_exec_escape_handles_special_chars_and_rejects_control() {
        assert_eq!(
            escape_desktop_exec_path(r#"/opt/a"b$c`d\e%f"#).as_deref(),
            Some(r#"/opt/a\"b\$c\`d\\e%%f"#)
        );
        assert_eq!(escape_desktop_exec_path("/opt/bad\nname"), None);
        assert_eq!(escape_desktop_exec_path("/opt/bad\0name"), None);
    }

    #[test]
    fn parse_bundle_identifier_extracts_clean_id_from_plist() {
        let plist = r#"
  <key>CFBundleExecutable</key>
  <string>rust-commander</string>
  <key>CFBundleIdentifier</key>
  <string>com.rustcommander.app</string>
  <key>CFBundleName</key>
  <string>RustCommander</string>
"#;
        assert_eq!(
            parse_bundle_identifier(plist).as_deref(),
            Some("com.rustcommander.app")
        );
        assert_eq!(parse_bundle_identifier("<dict></dict>"), None);
    }
}
