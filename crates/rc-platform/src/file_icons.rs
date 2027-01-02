use std::path::Path;

/// Decoded native OS icon payload returned by `extract_native_icon`.
#[derive(Debug, Clone)]
pub enum NativeIconData {
    /// Tightly-packed RGBA pixels (`width * height * 4` bytes).
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    },
    /// Encoded PNG bytes ready for decoding or direct display.
    Png(Vec<u8>),
}

/// Returns whether a file extension usually carries its own unique per-file icon.
fn is_per_file_icon_ext(ext_lower: &str) -> bool {
    matches!(ext_lower, "exe" | "lnk" | "ico" | "scr" | "cur" | "app")
}

/// Returns whether a directory path is a macOS `.app` bundle (note: `rc_vfs::split_name_ext`
/// yields an empty extension for directories, so we inspect `path.extension()` directly).
fn is_app_bundle_dir(path: &Path, is_dir: bool, ext_lower: &str) -> bool {
    is_dir
        && (ext_lower == "app"
            || path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("app")))
}

/// Build a stable cache key for an entry's OS-native icon.
pub fn native_icon_cache_key(path: &Path, is_dir: bool, extension: &str) -> String {
    let ext_lower = extension
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if is_dir {
        if is_app_bundle_dir(path, true, &ext_lower) {
            return format!("path:{}", path.to_string_lossy().to_ascii_lowercase());
        }
        return "dir".to_string();
    }
    if ext_lower.is_empty() {
        return "ext:__none__".to_string();
    }
    if is_per_file_icon_ext(&ext_lower) {
        format!("path:{}", path.to_string_lossy().to_ascii_lowercase())
    } else {
        format!("ext:{ext_lower}")
    }
}

/// Extract the OS-native small file/folder icon. Safe to call from a background worker thread.
pub fn extract_native_icon(path: &Path, is_dir: bool, extension: &str) -> Option<NativeIconData> {
    #[cfg(windows)]
    {
        windows_impl::extract(path, is_dir, extension)
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::extract(path, is_dir, extension)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = path;
        linux_impl::extract(is_dir, extension)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, is_dir, extension);
        None
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::{mpsc, OnceLock};

    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    };
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    use super::{is_per_file_icon_ext, NativeIconData};
    use crate::strip_extended_path_prefix;

    struct IconRequest {
        path: PathBuf,
        is_dir: bool,
        extension: String,
        reply: mpsc::SyncSender<Option<NativeIconData>>,
    }

    // Use a dedicated persistent STA worker thread instead of TLS `CoUninitialize()` in Drop
    // to avoid Windows loader-lock / FLS teardown deadlocks on thread exit.
    fn icon_worker_tx() -> Option<&'static mpsc::Sender<IconRequest>> {
        static WORKER_TX: OnceLock<Option<mpsc::Sender<IconRequest>>> = OnceLock::new();
        WORKER_TX
            .get_or_init(|| {
                let (tx, rx) = mpsc::channel::<IconRequest>();
                std::thread::Builder::new()
                    .name("rc-win-icon".to_string())
                    .spawn(move || unsafe {
                        let hr = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
                        let com_init = hr == 0 || hr == 1;
                        while let Ok(req) = rx.recv() {
                            let res = extract_on_sta(&req.path, req.is_dir, &req.extension);
                            let _ = req.reply.send(res);
                        }
                        if com_init {
                            CoUninitialize();
                        }
                    })
                    .ok()?;
                Some(tx)
            })
            .as_ref()
    }

    pub fn extract(path: &Path, is_dir: bool, extension: &str) -> Option<NativeIconData> {
        let tx = icon_worker_tx()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(IconRequest {
            path: path.to_path_buf(),
            is_dir,
            extension: extension.to_string(),
            reply: reply_tx,
        })
        .ok()?;
        reply_rx.recv().ok().flatten()
    }

    fn extract_on_sta(path: &Path, is_dir: bool, extension: &str) -> Option<NativeIconData> {
        let ext_lower = extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let use_real_path = !is_dir && is_per_file_icon_ext(&ext_lower);
        let target_str = if use_real_path {
            strip_extended_path_prefix(&path.to_string_lossy())
        } else if is_dir {
            "folder".to_string()
        } else if ext_lower.is_empty() {
            "file".to_string()
        } else {
            format!("file.{ext_lower}")
        };
        let wide: Vec<u16> = OsStr::new(&target_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let mut flags = SHGFI_ICON | SHGFI_SMALLICON;
        let attrs = if use_real_path {
            0
        } else {
            flags |= SHGFI_USEFILEATTRIBUTES;
            if is_dir {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            }
        };
        let ok = unsafe {
            SHGetFileInfoW(
                wide.as_ptr(),
                attrs,
                &mut shfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if ok == 0 || shfi.hIcon.is_null() {
            return None;
        }
        let icon_data = unsafe { hicon_to_rgba(shfi.hIcon) };
        unsafe {
            DestroyIcon(shfi.hIcon);
        }
        icon_data
    }

    fn make_top_down_bmi(w: i32, h: i32) -> BITMAPINFO {
        BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { std::mem::zeroed() }],
        }
    }

    unsafe fn hicon_to_rgba(
        hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    ) -> Option<NativeIconData> {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut info) == 0 {
            return None;
        }
        let result = (|| {
            let hbm_color = info.hbmColor;
            let hbm_mask = info.hbmMask;
            if hbm_color.is_null() {
                return None;
            }
            let mut bm: BITMAP = std::mem::zeroed();
            if GetObjectW(
                hbm_color as _,
                std::mem::size_of::<BITMAP>() as i32,
                &mut bm as *mut BITMAP as *mut _,
            ) == 0
            {
                return None;
            }
            let w = bm.bmWidth;
            let h = bm.bmHeight.abs();
            if w <= 0 || h <= 0 || w > 128 || h > 128 {
                return None;
            }
            let hdc = GetDC(ptr::null_mut());
            if hdc.is_null() {
                return None;
            }
            let mut bmi = make_top_down_bmi(w, h);
            let pixel_count = (w as usize) * (h as usize);
            let mut buf = vec![0u8; pixel_count * 4];
            let copied = GetDIBits(
                hdc,
                hbm_color,
                0,
                h as u32,
                buf.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let mut any_alpha = false;
            if copied != 0 {
                for px in buf.chunks_exact_mut(4) {
                    // BGRA -> RGBA
                    px.swap(0, 2);
                    if px[3] != 0 {
                        any_alpha = true;
                    }
                }
            }
            // Legacy icons without alpha channel store transparency in hbmMask.
            if copied != 0 && !any_alpha {
                let mut mask_applied = false;
                if !hbm_mask.is_null() {
                    let mut mask_bmi = make_top_down_bmi(w, h);
                    let mut mask_buf = vec![0u8; pixel_count * 4];
                    let mask_ok = GetDIBits(
                        hdc,
                        hbm_mask,
                        0,
                        h as u32,
                        mask_buf.as_mut_ptr() as *mut _,
                        &mut mask_bmi,
                        DIB_RGB_COLORS,
                    );
                    if mask_ok != 0 {
                        for (px, mpx) in buf.chunks_exact_mut(4).zip(mask_buf.chunks_exact(4)) {
                            px[3] = if mpx[0] == 0 { 255 } else { 0 };
                        }
                        mask_applied = true;
                    }
                }
                if !mask_applied {
                    for px in buf.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                }
            }
            ReleaseDC(ptr::null_mut(), hdc);
            if copied == 0 {
                return None;
            }
            Some(NativeIconData::Rgba {
                width: w as u32,
                height: h as u32,
                pixels: buf,
            })
        })();
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor as _);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask as _);
        }
        result
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{is_per_file_icon_ext, NativeIconData};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    pub fn extract(path: &Path, is_dir: bool, extension: &str) -> Option<NativeIconData> {
        let ext_lower = extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_png =
            std::env::temp_dir().join(format!("rc-icon-{}-{seq}.png", std::process::id()));
        let tmp_str = tmp_png.to_string_lossy().into_owned();
        let use_real_path = super::is_app_bundle_dir(path, is_dir, &ext_lower)
            || (!is_dir && is_per_file_icon_ext(&ext_lower));

        let script = if use_real_path {
            "use framework \"AppKit\"\n\
             on run argv\n\
               set targetPath to item 1 of argv\n\
               set outPath to item 2 of argv\n\
               set ws to current application's NSWorkspace's sharedWorkspace()\n\
               set icon to ws's iconForFile:targetPath\n\
               icon's setSize:{width:32, height:32}\n\
               set tiffData to icon's TIFFRepresentation()\n\
               set bmp to current application's NSBitmapImageRep's imageRepWithData:tiffData\n\
               set pngData to bmp's representationUsingType:(current application's NSBitmapImageFileTypePNG) |properties|:(missing value)\n\
               pngData's writeToFile:outPath atomically:true\n\
             end run"
        } else {
            "use framework \"AppKit\"\n\
             on run argv\n\
               set fileType to item 1 of argv\n\
               set outPath to item 2 of argv\n\
               set ws to current application's NSWorkspace's sharedWorkspace()\n\
               set icon to ws's iconForFileType:fileType\n\
               icon's setSize:{width:32, height:32}\n\
               set tiffData to icon's TIFFRepresentation()\n\
               set bmp to current application's NSBitmapImageRep's imageRepWithData:tiffData\n\
               set pngData to bmp's representationUsingType:(current application's NSBitmapImageFileTypePNG) |properties|:(missing value)\n\
               pngData's writeToFile:outPath atomically:true\n\
             end run"
        };

        let arg1 = if use_real_path {
            path.to_string_lossy().into_owned()
        } else if is_dir {
            "public.folder".to_string()
        } else {
            ext_lower
        };

        let status = Command::new("osascript")
            .args(["-e", script, "--", &arg1, &tmp_str])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()?;
        if !status.success() {
            let _ = fs::remove_file(&tmp_png);
            return None;
        }
        let bytes = fs::read(&tmp_png).ok();
        let _ = fs::remove_file(&tmp_png);
        bytes.filter(|b| !b.is_empty()).map(NativeIconData::Png)
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::fs;
    use std::path::PathBuf;

    use super::NativeIconData;

    fn icon_names_for(is_dir: bool, ext_lower: &str) -> &'static [&'static str] {
        if is_dir {
            return &["folder", "inode-directory"];
        }
        match ext_lower {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "tif" | "tiff" => {
                &["image-x-generic", "image-png", "image-jpeg"]
            }
            "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" => {
                &["audio-x-generic", "audio-mpeg"]
            }
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" => {
                &["video-x-generic", "video-mp4"]
            }
            "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "zst" => &[
                "package-x-generic",
                "application-x-archive",
                "application-zip",
            ],
            "pdf" => &["application-pdf", "x-office-document"],
            "doc" | "docx" | "odt" | "rtf" => &["x-office-document", "application-msword"],
            "xls" | "xlsx" | "ods" | "csv" => &["x-office-spreadsheet", "text-csv"],
            "ppt" | "pptx" | "odp" => &["x-office-presentation"],
            "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "c" | "h" | "cpp" | "hpp" | "go"
            | "java" | "cs" | "rb" | "php" | "swift" | "kt" | "lua" | "sql" | "sh" | "bat"
            | "ps1" | "html" | "css" | "xml" | "json" | "toml" | "yaml" | "yml" => &[
                "text-x-script",
                "text-x-generic",
                "application-x-executable",
            ],
            "txt" | "md" | "log" | "ini" | "cfg" | "conf" => &["text-x-generic", "text-plain"],
            "exe" | "appimage" | "deb" | "rpm" => {
                &["application-x-executable", "package-x-generic"]
            }
            _ => &["text-x-generic"],
        }
    }

    fn icon_search_roots() -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Some(xdg_home) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
            if !xdg_home.as_os_str().is_empty() && xdg_home.is_absolute() {
                roots.push(xdg_home.join("icons"));
            }
        } else if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(".local/share/icons"));
        }
        if let Some(xdg_dirs) = std::env::var_os("XDG_DATA_DIRS") {
            for dir in std::env::split_paths(&xdg_dirs) {
                if dir.is_absolute() {
                    let candidate = dir.join("icons");
                    if !roots.contains(&candidate) {
                        roots.push(candidate);
                    }
                }
            }
        }
        let usr_share = PathBuf::from("/usr/share/icons");
        if !roots.contains(&usr_share) {
            roots.push(usr_share);
        }
        roots
    }

    pub fn extract(is_dir: bool, extension: &str) -> Option<NativeIconData> {
        let ext_lower = extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let names = icon_names_for(is_dir, &ext_lower);
        let roots = icon_search_roots();
        let themes = ["Yaru", "Papirus", "breeze", "Adwaita", "gnome", "hicolor"];
        let sizes = [
            "24x24/places",
            "24x24/mimetypes",
            "32x32/places",
            "32x32/mimetypes",
            "22x22/places",
            "22x22/mimetypes",
            "16x16/places",
            "16x16/mimetypes",
            "48x48/places",
            "48x48/mimetypes",
            "24x24@2x/places",
            "24x24@2x/mimetypes",
        ];
        for root in &roots {
            for theme in themes {
                for size in sizes {
                    for name in names {
                        let candidate = root.join(theme).join(size).join(format!("{name}.png"));
                        if let Ok(bytes) = fs::read(&candidate) {
                            if !bytes.is_empty() {
                                return Some(NativeIconData::Png(bytes));
                            }
                        }
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_group_regular_types_and_isolate_executables() {
        assert_eq!(native_icon_cache_key(Path::new("/a/dir"), true, ""), "dir");
        assert_eq!(
            native_icon_cache_key(Path::new("/a/file.PDF"), false, "PDF"),
            "ext:pdf"
        );
        assert_eq!(
            native_icon_cache_key(Path::new("/a/b"), false, ""),
            "ext:__none__"
        );
        assert_ne!(
            native_icon_cache_key(Path::new("C:\\a.exe"), false, "exe"),
            native_icon_cache_key(Path::new("C:\\b.exe"), false, "exe")
        );
        assert_ne!(
            native_icon_cache_key(Path::new("/Applications/Foo.app"), true, "app"),
            native_icon_cache_key(Path::new("/Applications/Bar.app"), true, "app")
        );
    }
}
