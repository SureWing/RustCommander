use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use pinyin::ToPinyin;
use rc_vfs::{EntryKind, FileEntry, FileFlags};
use serde::{Deserialize, Serialize};

use crate::config::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Name,
    Extension,
    Size,
    Modified,
    Created,
    Accessed,
    Type,
    Attributes,
    ParentPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortSpec {
    pub field: SortField,
    pub direction: SortDirection,
    pub dirs_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            field: SortField::Name,
            direction: SortDirection::Asc,
            dirs_first: true,
        }
    }
}

/// Non-ASCII private-use sentinel placed before pinyin keys so Chinese entries sort
/// consistently after ASCII filenames (including literal `~*`) without interleaving.
const PINYIN_SORT_TAG: char = '\u{E000}';

fn push_chunk_sort_key(s: &str, out: &mut String) {
    out.clear();
    out.reserve(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else if let Some(py) = c.to_pinyin() {
            out.push(PINYIN_SORT_TAG);
            out.push_str(py.plain());
        } else {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
}

fn split_chunks(s: &str) -> Vec<(bool, &str)> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut chars = s.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        let is_digit = ch.is_ascii_digit();
        if start == idx {
            while let Some(&(_, next)) = chars.peek() {
                if next.is_ascii_digit() == is_digit {
                    chars.next();
                } else {
                    break;
                }
            }
            let end = chars.peek().map(|&(i, _)| i).unwrap_or(s.len());
            chunks.push((is_digit, &s[start..end]));
            start = end;
        }
    }
    chunks
}

/// Natural numeric + Chinese pinyin collation comparison (case-insensitive ASCII).
pub fn natural_pinyin_cmp(a: &str, b: &str) -> Ordering {
    let ca = split_chunks(a);
    let cb = split_chunks(b);
    let mut ka = String::new();
    let mut kb = String::new();
    for ((da, sa), (db, sb)) in ca.iter().zip(cb.iter()) {
        if *da && *db {
            let trimmed_a = sa.trim_start_matches('0');
            let trimmed_b = sb.trim_start_matches('0');
            let ord = trimmed_a
                .len()
                .cmp(&trimmed_b.len())
                .then_with(|| trimmed_a.cmp(trimmed_b))
                .then_with(|| sa.len().cmp(&sb.len()));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            push_chunk_sort_key(sa, &mut ka);
            push_chunk_sort_key(sb, &mut kb);
            let ord = ka.cmp(&kb);
            if ord != Ordering::Equal {
                return ord;
            }
        }
    }
    ca.len().cmp(&cb.len()).then_with(|| a.cmp(b))
}

pub fn format_entry_type(entry: &FileEntry, locale: Locale) -> String {
    let zh = locale == Locale::ZhCn;
    match entry.kind {
        EntryKind::Dir => {
            return if zh { "文件夹" } else { "Folder" }.to_string();
        }
        EntryKind::SymlinkDir => {
            return if zh { "目录链接" } else { "Dir Link" }.to_string();
        }
        EntryKind::SymlinkFile => {
            return if zh { "符号链接" } else { "Symbolic Link" }.to_string();
        }
        EntryKind::Other => {
            return if zh { "其他" } else { "Other" }.to_string();
        }
        EntryKind::File => {}
    }

    let ext = entry.extension.to_ascii_lowercase();
    if ext.is_empty() {
        return if zh { "文件" } else { "File" }.to_string();
    }
    let known = match ext.as_str() {
        "pdf" => Some(("PDF 文档", "PDF Document")),
        "doc" | "docx" | "odt" | "rtf" => Some(("Word 文档", "Document")),
        "xls" | "xlsx" | "csv" | "ods" => Some(("电子表格", "Spreadsheet")),
        "ppt" | "pptx" | "odp" => Some(("演示文稿", "Presentation")),
        "txt" | "md" | "log" => Some(("文本文档", "Text Document")),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "heic" | "tiff" => {
            Some(("图像文件", "Image"))
        }
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" => Some(("音频文件", "Audio")),
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" => Some(("视频文件", "Video")),
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" => Some(("压缩包", "Archive")),
        "exe" | "msi" | "app" | "dmg" | "deb" | "rpm" | "bat" | "cmd" | "sh" => {
            Some(("程序/脚本", "Executable"))
        }
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "go" | "java" | "c" | "cpp" | "h" | "hpp"
        | "cs" | "swift" | "kt" | "sql" | "html" | "css" | "json" | "toml" | "yaml" | "yml"
        | "xml" => Some(("源代码", "Source Code")),
        _ => None,
    };
    if let Some((zh_lbl, en_lbl)) = known {
        return if zh { zh_lbl } else { en_lbl }.to_string();
    }
    let upper = ext.to_ascii_uppercase();
    if zh {
        format!("{upper} 文件")
    } else {
        format!("{upper} File")
    }
}

/// Format compact Total Commander style attributes (`D/L/R/H/S/A/C`) or Unix `rwxr-xr-x` mode.
pub fn format_entry_attributes(entry: &FileEntry) -> String {
    if let Some(mode) = entry.unix_mode {
        let bit = |mask: u32, ch: char| if (mode & mask) != 0 { ch } else { '-' };
        let mut s = String::with_capacity(9);
        s.push(bit(0o400, 'r'));
        s.push(bit(0o200, 'w'));
        s.push(bit(0o100, 'x'));
        s.push(bit(0o040, 'r'));
        s.push(bit(0o020, 'w'));
        s.push(bit(0o010, 'x'));
        s.push(bit(0o004, 'r'));
        s.push(bit(0o002, 'w'));
        s.push(bit(0o001, 'x'));
        return s;
    }

    let mut s = String::with_capacity(6);
    if entry.is_dir() && entry.flags.contains(FileFlags::SYMLINK) {
        s.push_str("DL");
    } else if entry.is_dir() {
        s.push('D');
    } else if entry.flags.contains(FileFlags::SYMLINK) {
        s.push('L');
    } else {
        s.push('-');
    }
    s.push(if entry.flags.contains(FileFlags::READONLY) {
        'R'
    } else {
        '-'
    });
    s.push(if entry.flags.contains(FileFlags::HIDDEN) {
        'H'
    } else {
        '-'
    });
    s.push(if entry.flags.contains(FileFlags::SYSTEM) {
        'S'
    } else {
        '-'
    });
    s.push(if entry.flags.contains(FileFlags::ARCHIVE) {
        'A'
    } else {
        '-'
    });
    if entry.flags.contains(FileFlags::CLOUD_PLACEHOLDER) {
        s.push('C');
    }
    s
}

pub fn sort_entries(entries: &mut [FileEntry], spec: &SortSpec) {
    let empty = HashMap::new();
    sort_entries_with_sizes(entries, spec, &empty, Locale::ZhCn);
}

pub fn sort_entries_with_sizes(
    entries: &mut [FileEntry],
    spec: &SortSpec,
    folder_sizes: &HashMap<PathBuf, u64>,
    locale: Locale,
) {
    entries.sort_by(|a, b| {
        if spec.dirs_first {
            let dir_ord = b.is_dir().cmp(&a.is_dir());
            if dir_ord != Ordering::Equal {
                return dir_ord;
            }
        }
        let eff_size = |e: &FileEntry| {
            if e.is_dir() {
                folder_sizes.get(&e.path).copied().unwrap_or(0)
            } else {
                e.size
            }
        };
        let parent_str = |e: &FileEntry| {
            e.path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let primary = match spec.field {
            SortField::Name => natural_pinyin_cmp(&a.name, &b.name),
            SortField::Extension => natural_pinyin_cmp(&a.extension, &b.extension)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Size => eff_size(a)
                .cmp(&eff_size(b))
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Modified => a
                .modified
                .cmp(&b.modified)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Created => a
                .created
                .cmp(&b.created)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Accessed => a
                .accessed
                .cmp(&b.accessed)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Type => {
                natural_pinyin_cmp(&format_entry_type(a, locale), &format_entry_type(b, locale))
                    .then_with(|| natural_pinyin_cmp(&a.name, &b.name))
            }
            SortField::Attributes => format_entry_attributes(a)
                .cmp(&format_entry_attributes(b))
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::ParentPath => natural_pinyin_cmp(&parent_str(a), &parent_str(b))
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
        };
        if spec.direction == SortDirection::Desc {
            primary.reverse()
        } else {
            primary
        }
    });
}

pub struct QuickFilter;

impl QuickFilter {
    /// Matches whitespace-separated AND keywords (order-independent) against substring,
    /// fuzzy subsequence, Chinese full pinyin, or pinyin initials.
    pub fn matches(name: &str, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let tokens: Vec<&str> = q.split_whitespace().collect();
        if tokens.is_empty() {
            return true;
        }
        let lower_name = name.to_lowercase();
        let (full_py, initials) = to_pinyin_forms(name);
        tokens.into_iter().all(|tok| {
            lower_name.contains(tok)
                || full_py.contains(tok)
                || initials.contains(tok)
                || is_subsequence(&lower_name, tok)
                || is_subsequence(&initials, tok)
        })
    }
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars();
    for nc in needle.chars() {
        if !chars.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

fn to_pinyin_forms(s: &str) -> (String, String) {
    let mut full = String::with_capacity(s.len() * 2);
    let mut initials = String::with_capacity(s.len());
    for ch in s.chars() {
        if let Some(py) = ch.to_pinyin() {
            let plain = py.plain();
            full.push_str(plain);
            if let Some(first) = plain.chars().next() {
                initials.push(first);
            }
        } else {
            for lc in ch.to_lowercase() {
                full.push(lc);
                initials.push(lc);
            }
        }
    }
    (full, initials)
}

/// Byte range of filename stem for `F2` inline rename selection.
pub fn rename_stem_range(name: &str, is_dir: bool) -> Range<usize> {
    if is_dir {
        return 0..name.len();
    }
    match name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name.len() => 0..idx,
        _ => 0..name.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_and_pinyin_ordering() {
        assert_eq!(
            natural_pinyin_cmp("file2.txt", "file10.txt"),
            Ordering::Less
        );
        assert_eq!(natural_pinyin_cmp("北京", "上海"), Ordering::Less);
        // Literal `~` filenames must stay grouped before pinyin entries without interleaving.
        assert_eq!(natural_pinyin_cmp("~alpha", "北京"), Ordering::Less);
        assert_eq!(natural_pinyin_cmp("~zeta", "北京"), Ordering::Less);
        assert_eq!(natural_pinyin_cmp("~alpha", "~zeta"), Ordering::Less);
    }

    #[test]
    fn quick_filter_supports_pinyin_and_fuzzy() {
        assert!(QuickFilter::matches("工作文档.docx", "gzwd"));
        assert!(QuickFilter::matches("工作文档.docx", "wendang"));
        assert!(QuickFilter::matches("RustCommander", "rcmd"));
        assert!(!QuickFilter::matches("hello.txt", "zzz"));
    }

    #[test]
    fn quick_filter_supports_multi_keyword_and() {
        assert!(QuickFilter::matches("中国体育排名", "中国 排名"));
        assert!(QuickFilter::matches("中国文艺排名", "中国 排名"));
        assert!(!QuickFilter::matches("中国运动项目", "中国 排名"));
        // Order-independent and pinyin multi-token
        assert!(QuickFilter::matches("中国体育排名", "排名 中国"));
        assert!(QuickFilter::matches("中国文艺排名", "zg pm"));
        assert!(!QuickFilter::matches("中国运动项目", "zg pm"));
    }

    #[test]
    fn sort_entries_with_sizes_uses_folder_sizes() {
        let mk = |name: &str| FileEntry {
            name: name.into(),
            stem: name.into(),
            extension: String::new(),
            path: PathBuf::from(format!("/root/{name}")),
            kind: EntryKind::Dir,
            size: 0,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: None,
            flags: FileFlags::empty(),
        };
        let mut entries = vec![mk("small"), mk("huge"), mk("mid")];
        let mut sizes = HashMap::new();
        sizes.insert(PathBuf::from("/root/small"), 100);
        sizes.insert(PathBuf::from("/root/huge"), 9_000);
        sizes.insert(PathBuf::from("/root/mid"), 500);

        sort_entries_with_sizes(
            &mut entries,
            &SortSpec {
                field: SortField::Size,
                direction: SortDirection::Desc,
                dirs_first: true,
            },
            &sizes,
            Locale::ZhCn,
        );
        assert_eq!(
            entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["huge", "mid", "small"]
        );
    }

    #[test]
    fn format_type_and_attributes() {
        let dir = FileEntry {
            name: "docs".into(),
            stem: "docs".into(),
            extension: String::new(),
            path: PathBuf::from("/docs"),
            kind: EntryKind::Dir,
            size: 0,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: None,
            flags: FileFlags::READONLY | FileFlags::HIDDEN,
        };
        assert_eq!(format_entry_type(&dir, Locale::ZhCn), "文件夹");
        assert_eq!(format_entry_type(&dir, Locale::EnUs), "Folder");
        assert_eq!(format_entry_attributes(&dir), "DRH--");

        let pdf = FileEntry {
            name: "a.pdf".into(),
            stem: "a".into(),
            extension: "pdf".into(),
            path: PathBuf::from("/a.pdf"),
            kind: EntryKind::File,
            size: 10,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: Some(0o100755),
            flags: FileFlags::empty(),
        };
        assert_eq!(format_entry_type(&pdf, Locale::ZhCn), "PDF 文档");
        assert_eq!(format_entry_attributes(&pdf), "rwxr-xr-x");
    }

    #[test]
    fn rename_stem_range_respects_dotfiles_and_dirs() {
        assert_eq!(rename_stem_range("report.2026.pdf", false), 0..11);
        assert_eq!(rename_stem_range(".gitignore", false), 0..10);
        assert_eq!(rename_stem_range("v1.2", true), 0..4);
    }
}
