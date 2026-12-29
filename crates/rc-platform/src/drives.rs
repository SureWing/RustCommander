use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Root,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub label: String,
    pub path: PathBuf,
    pub kind: DriveKind,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// Enumerate drives/mount points (call off the UI thread so offline network mounts never block).
pub fn list_drives() -> Vec<DriveInfo> {
    #[cfg(windows)]
    {
        list_drives_windows()
    }
    #[cfg(target_os = "macos")]
    {
        list_drives_macos()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        list_drives_linux()
    }
}

#[cfg(windows)]
fn list_drives_windows() -> Vec<DriveInfo> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root_str = format!("{letter}:\\");
        let wide: Vec<u16> = OsStr::new(&root_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let kind = match unsafe { GetDriveTypeW(wide.as_ptr()) } {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => DriveKind::Network,
            5 => DriveKind::Optical,
            6 => DriveKind::RamDisk,
            _ => DriveKind::Unknown,
        };
        let (free_bytes, total_bytes) = if kind == DriveKind::Network {
            (None, None) // Avoid blocking on offline network shares.
        } else {
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut free = 0u64;
            let ok = unsafe {
                GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut free)
            };
            if ok != 0 {
                (Some(free_avail), Some(total))
            } else {
                (None, None)
            }
        };
        out.push(DriveInfo {
            label: format!("{letter}:"),
            path: PathBuf::from(root_str),
            kind,
            free_bytes,
            total_bytes,
        });
    }
    out
}

#[cfg(all(unix, not(target_os = "macos")))]
fn list_drives_linux() -> Vec<DriveInfo> {
    let mut out = vec![DriveInfo {
        label: "/".to_string(),
        path: PathBuf::from("/"),
        kind: DriveKind::Root,
        free_bytes: None,
        total_bytes: None,
    }];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        out.push(DriveInfo {
            label: "Home".to_string(),
            path: home,
            kind: DriveKind::Fixed,
            free_bytes: None,
            total_bytes: None,
        });
    }
    if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut cols = line.split_whitespace();
            let (_dev, mnt) = match (cols.next(), cols.next()) {
                (Some(d), Some(m)) => (d, m),
                _ => continue,
            };
            if (mnt.starts_with("/media/")
                || mnt.starts_with("/mnt/")
                || mnt.starts_with("/run/media/"))
                && !out.iter().any(|d| d.path == std::path::Path::new(mnt))
            {
                let p = PathBuf::from(mnt);
                let label = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| mnt.to_string());
                out.push(DriveInfo {
                    label,
                    path: p,
                    kind: DriveKind::Removable,
                    free_bytes: None,
                    total_bytes: None,
                });
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn list_drives_macos() -> Vec<DriveInfo> {
    let mut out = vec![DriveInfo {
        label: "/".to_string(),
        path: PathBuf::from("/"),
        kind: DriveKind::Root,
        free_bytes: None,
        total_bytes: None,
    }];
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        for entry in rd.flatten() {
            let p = entry.path();
            out.push(DriveInfo {
                label: entry.file_name().to_string_lossy().into_owned(),
                path: p,
                kind: DriveKind::Fixed,
                free_bytes: None,
                total_bytes: None,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_drives_returns_at_least_one_root() {
        let drives = list_drives();
        assert!(!drives.is_empty());
    }
}
