use std::fs;
use std::path::{Path, PathBuf};

use crate::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendToKind {
    CompressedFolder,
    DesktopShortcut,
    DocumentsFolder,
    ExecutableOrLink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendToTarget {
    pub display_name: String,
    pub path: PathBuf,
    pub kind: SendToKind,
}

pub fn classify_sendto_target(path: &Path) -> (String, SendToKind) {
    let fname = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = fname.to_ascii_lowercase();

    if lower.ends_with(".zfsendtotarget") {
        let label = strip_known_ext(&fname, ".ZFSendToTarget");
        return (label, SendToKind::CompressedFolder);
    }
    if lower.ends_with(".desklink") {
        let label = strip_known_ext(&fname, ".DeskLink");
        return (label, SendToKind::DesktopShortcut);
    }
    if lower.ends_with(".mydocs") {
        let label = strip_known_ext(&fname, ".mydocs");
        return (label, SendToKind::DocumentsFolder);
    }
    if lower.ends_with(".lnk")
        || lower.ends_with(".exe")
        || lower.ends_with(".bat")
        || lower.ends_with(".cmd")
        || lower.ends_with(".ps1")
    {
        let label = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(fname);
        return (label, SendToKind::ExecutableOrLink);
    }
    if lower.ends_with(".mapimail") {
        let label = strip_known_ext(&fname, ".MAPIMail");
        return (label, SendToKind::Other);
    }
    (fname, SendToKind::Other)
}

fn strip_known_ext(name: &str, suffix: &str) -> String {
    if name.len() > suffix.len()
        && name
            .to_ascii_lowercase()
            .ends_with(&suffix.to_ascii_lowercase())
    {
        name[..name.len() - suffix.len()].to_string()
    } else {
        name.to_string()
    }
}

/// Returns `%APPDATA%\Microsoft\Windows\SendTo` on Windows.
pub fn sendto_folder_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join(r"Microsoft\Windows\SendTo"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Enumerate all user SendTo targets from `%APPDATA%\Microsoft\Windows\SendTo`.
pub fn list_sendto_targets() -> Vec<SendToTarget> {
    let Some(dir) = sendto_folder_path() else {
        return Vec::new();
    };
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if fname == "desktop.ini" {
            continue;
        }
        let (fallback_name, kind) = classify_sendto_target(&path);
        let display_name = windows_display_name(&path)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback_name);
        out.push(SendToTarget {
            display_name,
            path,
            kind,
        });
    }
    out.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    out
}

#[cfg(windows)]
fn windows_display_name(path: &Path) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME};

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = shfi
        .szDisplayName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(shfi.szDisplayName.len());
    Some(String::from_utf16_lossy(&shfi.szDisplayName[..len]))
}

#[cfg(not(windows))]
fn windows_display_name(_path: &Path) -> Option<String> {
    None
}

/// Return the current user's Documents folder path (for SendTo `.mydocs`).
pub fn user_documents_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents"))
    }
}

/// Create real Windows `.lnk` shortcuts on the Desktop pointing to each item in `paths`.
pub fn create_desktop_shortcuts(paths: &[PathBuf]) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        use std::process::Command;
        if paths.is_empty() {
            return Ok(());
        }
        // Escape ASCII and Unicode single-quote delimiters PowerShell accepts, and strip `\\?\`.
        let esc = |s: &str| {
            let clean = s
                .strip_prefix(r"\\?\UNC\")
                .map(|r| format!(r"\\{r}"))
                .or_else(|| s.strip_prefix(r"\\?\").map(str::to_string))
                .unwrap_or_else(|| s.to_string());
            clean
                .replace('\'', "''")
                .replace('\u{2018}', "\u{2018}\u{2018}")
                .replace('\u{2019}', "\u{2019}\u{2019}")
                .replace('\u{201A}', "\u{201A}\u{201A}")
                .replace('\u{201B}', "\u{201B}\u{201B}")
        };
        let mut script = String::from(
            "$ws = New-Object -ComObject WScript.Shell; \
             $desk = [Environment]::GetFolderPath('Desktop'); ",
        );
        for p in paths {
            let p_str = p.to_string_lossy();
            let base = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Shortcut".into());
            let lnk_name = format!("{base} - Shortcut.lnk");
            script.push_str(&format!(
                "$dst = Join-Path $desk '{}'; $i = 2; \
                 while (Test-Path -LiteralPath $dst) {{ $dst = Join-Path $desk ('{} (' + $i + ').lnk'); $i++ }}; \
                 $s = $ws.CreateShortcut($dst); \
                 $s.TargetPath = '{}'; \
                 $s.Save(); ",
                esc(&lnk_name),
                esc(&format!("{base} - Shortcut")),
                esc(&p_str)
            ));
        }
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let status = Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !status.success() {
            return Err(PlatformError::Io(std::io::Error::other(
                "failed to create desktop shortcut(s)",
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err(PlatformError::Unsupported(
            "desktop shortcuts via SendTo are Windows-only",
        ))
    }
}

/// Launch a SendTo shortcut/executable with the selected paths as arguments.
pub fn launch_sendto_target(target: &Path, paths: &[PathBuf]) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let to_wide =
            |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
        let params = paths
            .iter()
            .map(|p| quote_win_arg(&p.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" ");
        let verb = to_wide(OsStr::new("open"));
        let file = to_wide(target.as_os_str());
        let args = to_wide(OsStr::new(&params));
        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                args.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as isize) <= 32 {
            return Err(PlatformError::Io(std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (target, paths);
        Err(PlatformError::Unsupported(
            "SendTo target launch is Windows-only",
        ))
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn quote_win_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..backslashes * 2 + 1 {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..backslashes * 2 {
        out.push('\\');
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_win_arg_escapes_trailing_backslash() {
        assert_eq!(quote_win_arg(r"C:\"), r#""C:\\""#);
        assert_eq!(
            quote_win_arg(r#"C:\dir\a "b".txt"#),
            r#""C:\dir\a \"b\".txt""#
        );
    }

    #[test]
    fn classify_sendto_targets_correctly() {
        assert_eq!(
            classify_sendto_target(Path::new("Compressed (zipped) Folder.ZFSendToTarget")),
            (
                "Compressed (zipped) Folder".to_string(),
                SendToKind::CompressedFolder
            )
        );
        assert_eq!(
            classify_sendto_target(Path::new("Desktop (create shortcut).DeskLink")),
            (
                "Desktop (create shortcut)".to_string(),
                SendToKind::DesktopShortcut
            )
        );
        assert_eq!(
            classify_sendto_target(Path::new("Documents.mydocs")),
            ("Documents".to_string(), SendToKind::DocumentsFolder)
        );
        assert_eq!(
            classify_sendto_target(Path::new("Notepad++.lnk")),
            ("Notepad++".to_string(), SendToKind::ExecutableOrLink)
        );
    }
}
