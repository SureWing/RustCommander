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

#[cfg(windows)]
fn known_folder_path(folder_id: &windows::core::GUID) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    unsafe {
        let raw = SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None).ok()?;
        let mut len = 0usize;
        while *raw.0.add(len) != 0 {
            len += 1;
        }
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw.0, len)));
        CoTaskMemFree(Some(raw.0 as *const _));
        Some(path)
    }
}

/// Returns the user's Windows SendTo folder via `SHGetKnownFolderPath` with env fallback.
pub fn sendto_folder_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::FOLDERID_SendTo;
        known_folder_path(&FOLDERID_SendTo).or_else(|| {
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\SendTo"))
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Enumerate all user SendTo targets from the SendTo folder.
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
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let _com_guard = ComGuard(hr == 0 || hr == 1);

    let clean = crate::strip_extended_path_prefix(&path.to_string_lossy());
    let wide: Vec<u16> = OsStr::new(&clean)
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
        use windows::Win32::UI::Shell::FOLDERID_Documents;
        known_folder_path(&FOLDERID_Documents)
            .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")))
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
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        if paths.is_empty() {
            return Ok(());
        }
        // Pass targets over UTF-8 stdin to avoid the 32 KiB command-line limit and quote escaping bugs.
        let script = "\
$ErrorActionPreference = 'Stop'
try {
  [Console]::InputEncoding = [System.Text.Encoding]::UTF8
  $ws = New-Object -ComObject WScript.Shell
  $desk = [Environment]::GetFolderPath('Desktop')
  while ($null -ne ($line = [Console]::ReadLine())) {
    if ([string]::IsNullOrEmpty($line)) { continue }
    $base = [System.IO.Path]::GetFileName($line)
    if ([string]::IsNullOrEmpty($base)) {
      $drive = $line.TrimEnd('\\', '/')
      if ($drive.EndsWith(':')) { $base = $drive.TrimEnd(':') } else { $base = 'Shortcut' }
    }
    $dst = Join-Path $desk ($base + ' - Shortcut.lnk')
    $i = 2
    while (Test-Path -LiteralPath $dst) {
      $dst = Join-Path $desk ($base + ' - Shortcut (' + $i + ').lnk')
      $i++
    }
    $s = $ws.CreateShortcut($dst)
    $s.TargetPath = $line
    $s.Save()
  }
} catch {
  [Console]::Error.WriteLine($_)
  exit 1
}";
        let mut payload = String::new();
        for p in paths {
            let clean = crate::strip_extended_path_prefix(&p.to_string_lossy());
            if !clean.is_empty() && !clean.contains(['\r', '\n']) {
                payload.push_str(&clean);
                payload.push('\n');
            }
        }
        if payload.is_empty() {
            return Ok(());
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                script,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(payload.as_bytes());
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            let msg = if detail.is_empty() {
                "failed to create desktop shortcut(s)".to_string()
            } else {
                format!("failed to create desktop shortcut(s): {detail}")
            };
            return Err(PlatformError::Io(std::io::Error::other(msg)));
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
        let target_clean = crate::strip_extended_path_prefix(&target.to_string_lossy());
        let params = paths
            .iter()
            .map(|p| quote_win_arg(&crate::strip_extended_path_prefix(&p.to_string_lossy())))
            .collect::<Vec<_>>()
            .join(" ");
        let verb = to_wide(OsStr::new("open"));
        let file = to_wide(OsStr::new(&target_clean));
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
        let code = res as isize;
        if code <= 32 {
            return Err(crate::system::shell_execute_error(code));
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
