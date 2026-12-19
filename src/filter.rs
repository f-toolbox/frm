use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::cli::EntryType;
use ftool_common::{SizeFilter, parse_cutoff};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

impl EntryKind {
    pub fn from_meta(meta: &Metadata) -> Self {
        let file_type = meta.file_type();
        if file_type.is_dir() {
            Self::Directory
        } else if file_type.is_symlink() {
            Self::Symlink
        } else if file_type.is_file() {
            Self::File
        } else {
            Self::Other
        }
    }
}

fn is_dir_empty(path: &Path) -> bool {
    let Ok(mut entries) = std::fs::read_dir(path) else {
        return false;
    };
    entries.next().is_none()
}

#[derive(Clone)]
pub struct Rule {
    older: Option<i64>,
    newer: Option<i64>,
    size: Option<SizeFilter>,
    empty: bool,
    types: Vec<EntryType>,
}

impl Rule {
    pub fn build(
        older_than: Option<&str>,
        newer_than: Option<&str>,
        size: Option<&str>,
        empty: bool,
        types: &[EntryType],
        now_sec: i64,
    ) -> Result<Self, String> {
        let older = older_than
            .map(|spec| parse_cutoff(spec, now_sec))
            .transpose()
            .map_err(|error| error.to_string())?;
        let newer = newer_than
            .map(|spec| parse_cutoff(spec, now_sec))
            .transpose()
            .map_err(|error| error.to_string())?;
        let size = size
            .map(SizeFilter::parse)
            .transpose()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            older,
            newer,
            size,
            empty,
            types: types.to_vec(),
        })
    }

    pub fn is_active(&self) -> bool {
        self.older.is_some()
            || self.newer.is_some()
            || self.size.is_some()
            || self.empty
            || !self.types.is_empty()
    }

    pub fn matches(&self, kind: EntryKind, meta: &Metadata, path: &Path) -> bool {
        if !self.types.is_empty() {
            let matched = self.types.iter().any(|entry_type| {
                matches!(
                    (entry_type, kind),
                    (EntryType::File, EntryKind::File)
                        | (EntryType::Directory, EntryKind::Directory)
                        | (EntryType::Symlink, EntryKind::Symlink)
                )
            });
            if !matched {
                return false;
            }
        }
        if let Some(size) = self.size
            && (kind != EntryKind::File || !size.matches(meta.len()))
        {
            return false;
        }
        let mtime = meta.mtime();
        if let Some(older) = self.older
            && mtime >= older
        {
            return false;
        }
        if let Some(newer) = self.newer
            && mtime <= newer
        {
            return false;
        }
        if self.empty {
            let matches_empty = match kind {
                EntryKind::File => meta.len() == 0,
                EntryKind::Directory => is_dir_empty(path),
                _ => false,
            };
            if !matches_empty {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_match_combinations() {
        let dir = std::env::temp_dir().join(format!("frm_filter_probe_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file");
        std::fs::write(&file, b"hello").unwrap();
        let meta = std::fs::symlink_metadata(&file).unwrap();

        let rule = Rule::build(None, None, Some("+3"), false, &[], 0).unwrap();
        assert!(rule.matches(EntryKind::File, &meta, &file));
        let rule = Rule::build(None, None, None, false, &[EntryType::Directory], 0).unwrap();
        assert!(!rule.matches(EntryKind::File, &meta, &file));
        let rule = Rule::build(None, None, None, true, &[], 0).unwrap();
        assert!(!rule.matches(EntryKind::File, &meta, &file));
        let empty_file = dir.join("empty");
        std::fs::write(&empty_file, b"").unwrap();
        let empty_meta = std::fs::symlink_metadata(&empty_file).unwrap();
        assert!(rule.matches(EntryKind::File, &empty_meta, &empty_file));
        let dir_meta = std::fs::symlink_metadata(&dir).unwrap();
        assert!(!rule.matches(EntryKind::Directory, &dir_meta, &dir));
        let empty_dir = dir.join("empty_dir");
        std::fs::create_dir(&empty_dir).unwrap();
        let empty_dir_meta = std::fs::symlink_metadata(&empty_dir).unwrap();
        assert!(rule.matches(EntryKind::Directory, &empty_dir_meta, &empty_dir));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
