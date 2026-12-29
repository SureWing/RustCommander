use std::cmp::Ordering;
use std::ops::Range;

use pinyin::ToPinyin;
use rc_vfs::FileEntry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Name,
    Extension,
    Size,
    Modified,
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

fn char_sort_key(c: char) -> String {
    if c.is_ascii() {
        c.to_ascii_lowercase().to_string()
    } else if let Some(py) = c.to_pinyin() {
        format!("~{}", py.plain())
    } else {
        c.to_lowercase().collect()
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
            let ka: String = sa.chars().map(char_sort_key).collect();
            let kb: String = sb.chars().map(char_sort_key).collect();
            let ord = ka.cmp(&kb);
            if ord != Ordering::Equal {
                return ord;
            }
        }
    }
    ca.len().cmp(&cb.len()).then_with(|| a.cmp(b))
}

pub fn sort_entries(entries: &mut [FileEntry], spec: &SortSpec) {
    entries.sort_by(|a, b| {
        if spec.dirs_first {
            let dir_ord = b.is_dir().cmp(&a.is_dir());
            if dir_ord != Ordering::Equal {
                return dir_ord;
            }
        }
        let primary = match spec.field {
            SortField::Name => natural_pinyin_cmp(&a.name, &b.name),
            SortField::Extension => natural_pinyin_cmp(&a.extension, &b.extension)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_pinyin_cmp(&a.name, &b.name)),
            SortField::Modified => a
                .modified
                .cmp(&b.modified)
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
    /// Matches direct substring, fuzzy subsequence, Chinese full pinyin, or pinyin initials.
    pub fn matches(name: &str, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let lower_name = name.to_lowercase();
        if lower_name.contains(&q) {
            return true;
        }
        if is_subsequence(&lower_name, &q) {
            return true;
        }
        let (full_py, initials) = to_pinyin_forms(name);
        full_py.contains(&q) || initials.contains(&q) || is_subsequence(&initials, &q)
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
    }

    #[test]
    fn quick_filter_supports_pinyin_and_fuzzy() {
        assert!(QuickFilter::matches("工作文档.docx", "gzwd"));
        assert!(QuickFilter::matches("工作文档.docx", "wendang"));
        assert!(QuickFilter::matches("RustCommander", "rcmd"));
        assert!(!QuickFilter::matches("hello.txt", "zzz"));
    }

    #[test]
    fn rename_stem_range_respects_dotfiles_and_dirs() {
        assert_eq!(rename_stem_range("report.2026.pdf", false), 0..11);
        assert_eq!(rename_stem_range(".gitignore", false), 0..10);
        assert_eq!(rename_stem_range("v1.2", true), 0..4);
    }
}
