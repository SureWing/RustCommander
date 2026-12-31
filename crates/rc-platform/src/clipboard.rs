use std::path::PathBuf;

use crate::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub op: ClipboardOp,
    pub paths: Vec<PathBuf>,
}

pub fn write_file_clipboard(files: &ClipboardFiles) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        write_clipboard_windows(files)
    }
    #[cfg(target_os = "linux")]
    {
        write_clipboard_linux(files)
    }
    #[cfg(target_os = "macos")]
    {
        write_clipboard_macos(files)
    }
}

pub fn read_file_clipboard() -> Result<Option<ClipboardFiles>, PlatformError> {
    #[cfg(windows)]
    {
        read_clipboard_windows()
    }
    #[cfg(target_os = "linux")]
    {
        read_clipboard_linux()
    }
    #[cfg(target_os = "macos")]
    {
        read_clipboard_macos()
    }
}

#[cfg(windows)]
fn write_clipboard_windows(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
    use windows_sys::Win32::UI::Shell::DROPFILES;

    const CF_HDROP: u32 = 15;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;

    if files.paths.is_empty() {
        return Ok(());
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in &files.paths {
        let raw = p.to_string_lossy();
        let clean = raw
            .strip_prefix(r"\\?\UNC\")
            .map(|r| format!(r"\\{r}"))
            .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_string))
            .unwrap_or_else(|| raw.into_owned());
        if clean.contains('\0') {
            continue;
        }
        wide_list.extend(clean.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0); // double null terminator

    let byte_len = wide_list
        .len()
        .checked_mul(size_of::<u16>())
        .and_then(|n| n.checked_add(size_of::<DROPFILES>()))
        .ok_or_else(|| PlatformError::Clipboard("clipboard payload too large".into()))?;

    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(PlatformError::Clipboard("OpenClipboard failed".into()));
        }
        if EmptyClipboard() == 0 {
            CloseClipboard();
            return Err(PlatformError::Clipboard("EmptyClipboard failed".into()));
        }

        let hmem = GlobalAlloc(GHND, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return Err(PlatformError::Clipboard("GlobalAlloc failed".into()));
        }
        let locked = GlobalLock(hmem) as *mut u8;
        if locked.is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            CloseClipboard();
            return Err(PlatformError::Clipboard("GlobalLock failed".into()));
        }
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        ptr::write(locked as *mut DROPFILES, header);
        let dst_chars = locked.add(size_of::<DROPFILES>()) as *mut u16;
        ptr::copy_nonoverlapping(wide_list.as_ptr(), dst_chars, wide_list.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_HDROP, hmem).is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            CloseClipboard();
            return Err(PlatformError::Clipboard("SetClipboardData failed".into()));
        }

        let fmt_name: Vec<u16> = OsStr::new("Preferred DropEffect")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let drop_fmt = RegisterClipboardFormatW(fmt_name.as_ptr());
        if drop_fmt != 0 {
            let eff_mem = GlobalAlloc(GHND, size_of::<u32>());
            if !eff_mem.is_null() {
                let eff_ptr = GlobalLock(eff_mem) as *mut u32;
                if !eff_ptr.is_null() {
                    *eff_ptr = match files.op {
                        ClipboardOp::Copy => DROPEFFECT_COPY,
                        ClipboardOp::Cut => DROPEFFECT_MOVE,
                    };
                    GlobalUnlock(eff_mem);
                    if SetClipboardData(drop_fmt, eff_mem).is_null() {
                        let _ = windows_sys::Win32::Foundation::GlobalFree(eff_mem);
                    }
                } else {
                    let _ = windows_sys::Win32::Foundation::GlobalFree(eff_mem);
                }
            }
        }
        CloseClipboard();
    }
    Ok(())
}

#[cfg(windows)]
fn read_clipboard_windows() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    const CF_HDROP: u32 = 15;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;
    const MAX_FILES: u32 = 100_000;
    const MAX_PATH_CHARS: u32 = 32_768;

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Ok(None);
        }
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(PlatformError::Clipboard("OpenClipboard failed".into()));
        }
        let hdrop = GetClipboardData(CF_HDROP);
        if hdrop.is_null() {
            CloseClipboard();
            return Ok(None);
        }
        let count = DragQueryFileW(hdrop as _, u32::MAX, ptr::null_mut(), 0).min(MAX_FILES);
        let mut paths = Vec::with_capacity((count as usize).min(1024));
        for i in 0..count {
            let len = DragQueryFileW(hdrop as _, i, ptr::null_mut(), 0);
            if len == 0 || len > MAX_PATH_CHARS {
                continue;
            }
            let Some(buf_len) = (len as usize).checked_add(1) else {
                continue;
            };
            let mut buf = vec![0u16; buf_len];
            let written = DragQueryFileW(hdrop as _, i, buf.as_mut_ptr(), len + 1);
            if written == 0 {
                continue;
            }
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..(written as usize).min(len as usize)],
            )));
        }

        let mut op = ClipboardOp::Copy;
        let fmt_name: Vec<u16> = OsStr::new("Preferred DropEffect")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let drop_fmt = RegisterClipboardFormatW(fmt_name.as_ptr());
        if drop_fmt != 0 && IsClipboardFormatAvailable(drop_fmt) != 0 {
            let eff = GetClipboardData(drop_fmt);
            if !eff.is_null() && GlobalSize(eff) >= std::mem::size_of::<u32>() {
                let p = GlobalLock(eff) as *const u32;
                if !p.is_null() {
                    let flags = *p;
                    if (flags & DROPEFFECT_MOVE) != 0 && (flags & DROPEFFECT_COPY) == 0 {
                        op = ClipboardOp::Cut;
                    }
                    GlobalUnlock(eff);
                }
            }
        }
        CloseClipboard();
        if paths.is_empty() {
            Ok(None)
        } else {
            Ok(Some(ClipboardFiles { op, paths }))
        }
    }
}

#[cfg(target_os = "linux")]
fn write_clipboard_linux(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mode = match files.op {
        ClipboardOp::Copy => "copy",
        ClipboardOp::Cut => "cut",
    };
    let mut payload = String::from(mode);
    for p in &files.paths {
        payload.push_str("\nfile://");
        payload.push_str(&encode_file_uri_path(&p.to_string_lossy()));
    }
    let try_cmd = |cmd: &str, args: &[&str]| -> bool {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(payload.as_bytes());
            }
            return child.wait().is_ok_and(|s| s.success());
        }
        false
    };
    if try_cmd("wl-copy", &["--type", "x-special/gnome-copied-files"])
        || try_cmd(
            "xclip",
            &[
                "-selection",
                "clipboard",
                "-t",
                "x-special/gnome-copied-files",
            ],
        )
    {
        Ok(())
    } else {
        Err(PlatformError::Clipboard(
            "neither wl-copy nor xclip available".into(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn read_clipboard_linux() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::process::Command;

    let output = {
        let wl = Command::new("wl-paste")
            .args(["--type", "x-special/gnome-copied-files"])
            .output();
        match wl {
            Ok(out) if out.status.success() => Some(out),
            _ => Command::new("xclip")
                .args([
                    "-selection",
                    "clipboard",
                    "-o",
                    "-t",
                    "x-special/gnome-copied-files",
                ])
                .output()
                .ok(),
        }
    };
    let Some(out) = output.filter(|o| o.status.success()) else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let op = match lines.next() {
        Some("cut") => ClipboardOp::Cut,
        Some("copy") => ClipboardOp::Copy,
        _ => return Ok(None),
    };
    let paths: Vec<PathBuf> = lines
        .filter_map(|l| {
            l.strip_prefix("file://localhost")
                .or_else(|| l.strip_prefix("file://"))
        })
        .map(decode_file_uri_path)
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        Ok(None)
    } else {
        Ok(Some(ClipboardFiles { op, paths }))
    }
}

#[cfg(target_os = "macos")]
fn macos_clipboard_state() -> &'static std::sync::Mutex<Option<(ClipboardOp, Vec<PathBuf>, i64)>> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<Option<(ClipboardOp, Vec<PathBuf>, i64)>>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(target_os = "macos")]
fn write_clipboard_macos(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::process::Command;

    if files.paths.is_empty() {
        return Ok(());
    }
    let script = r#"ObjC.import("AppKit");
function run(argv) {
  var pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  var arr = $.NSMutableArray.array;
  for (var i = 0; i < argv.length; i++) {
    arr.addObject($.NSURL.fileURLWithPath($(argv[i])));
  }
  pb.writeObjects(arr);
  return String(pb.changeCount);
}"#;
    let mut cmd = Command::new("osascript");
    cmd.args(["-l", "JavaScript", "-e", script, "--"]);
    for p in &files.paths {
        cmd.arg(p.as_os_str());
    }
    let change_count = cmd
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<i64>()
                .ok()
        })
        .unwrap_or(0);
    if let Ok(mut guard) = macos_clipboard_state().lock() {
        *guard = Some((files.op, files.paths.clone(), change_count));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn read_clipboard_macos() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::process::Command;

    let script = r#"ObjC.import("AppKit");
function run() {
  var pb = $.NSPasteboard.generalPasteboard;
  var out = [String(pb.changeCount)];
  var opts = $({NSPasteboardURLReadingFileURLsOnlyKey: true});
  var objs = pb.readObjectsForClassesOptions($([$.NSURL]), opts);
  if (objs) {
    var count = objs.count;
    for (var i = 0; i < count; i++) {
      var u = objs.objectAtIndex(i);
      if (u && u.isFileURL) {
        out.push(ObjC.unwrap(u.path));
      }
    }
  }
  return out.join("\n");
}"#;
    let output = Command::new("osascript")
        .args(["-l", "JavaScript", "-e", script])
        .output()
        .ok()
        .filter(|o| o.status.success());
    let Some(output) = output else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let change_count = lines
        .next()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(-1);
    let paths: Vec<PathBuf> = lines
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        // Pasteboard no longer holds file URLs (e.g. text was copied after a cut): clear stale state.
        if let Ok(mut guard) = macos_clipboard_state().lock() {
            *guard = None;
        }
        return Ok(None);
    }
    let mut op = ClipboardOp::Copy;
    if let Ok(guard) = macos_clipboard_state().lock() {
        if let Some((stored_op, _, stored_cc)) = guard.as_ref() {
            if *stored_cc != 0 && *stored_cc == change_count && *stored_op == ClipboardOp::Cut {
                op = ClipboardOp::Cut;
            }
        }
    }
    Ok(Some(ClipboardFiles { op, paths }))
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn encode_file_uri_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn decode_file_uri_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_encode_decode_roundtrip() {
        let p = "/home/user/我的 文档/a #1 100%.txt";
        let enc = encode_file_uri_path(p);
        assert!(!enc.contains(' '));
        assert!(!enc.contains('#'));
        assert_eq!(decode_file_uri_path(&enc), p);
    }
}
