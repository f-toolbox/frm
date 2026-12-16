use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::cli::EntryType;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeFilter {
    Greater(u64),
    Less(u64),
    Exact(u64),
}

impl SizeFilter {
    pub fn parse(value: &str) -> Result<Self, String> {
        let value = value.trim();
        if value.is_empty() {
            return Err("empty size filter".to_string());
        }
        let (prefix, rest) = if let Some(rest) = value.strip_prefix('+') {
            ('+', rest)
        } else if let Some(rest) = value.strip_prefix('-') {
            ('-', rest)
        } else {
            ('=', value)
        };
        let bytes = parse_size_bytes(rest)?;
        Ok(match prefix {
            '+' => Self::Greater(bytes),
            '-' => Self::Less(bytes),
            _ => Self::Exact(bytes),
        })
    }

    pub fn matches(&self, size: u64) -> bool {
        match *self {
            Self::Greater(threshold) => size > threshold,
            Self::Less(threshold) => size < threshold,
            Self::Exact(threshold) => size == threshold,
        }
    }
}

fn parse_size_bytes(value: &str) -> Result<u64, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("empty size".to_string());
    }
    let (digits, unit) = value.split_at(
        value
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(value.len()),
    );
    let number: u64 = digits
        .parse()
        .map_err(|_| format!("invalid number in size: '{digits}'"))?;
    let multiplier: u64 = match unit.to_ascii_uppercase().as_str() {
        "" | "B" | "C" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        "T" | "TB" | "TIB" => 1024 * 1024 * 1024 * 1024,
        other => return Err(format!("unknown size unit: '{other}'")),
    };
    number
        .checked_mul(multiplier)
        .ok_or_else(|| "size overflow".to_string())
}

fn duration_seconds(unit: &str) -> Result<i64, String> {
    match unit {
        "M" => Ok(30 * 86400),
        _ => match unit.to_ascii_lowercase().as_str() {
            "" | "s" => Ok(1),
            "m" => Ok(60),
            "h" => Ok(3600),
            "d" => Ok(86400),
            "w" => Ok(7 * 86400),
            "mo" => Ok(30 * 86400),
            "y" => Ok(365 * 86400),
            other => Err(format!("unknown time unit: '{other}'")),
        },
    }
}

fn parse_datetime_threshold(value: &str) -> Result<i64, String> {
    let (date_part, time_part) = match value.split_once(['T', ' ']) {
        Some((date, time)) => (date, Some(time)),
        None => (value, None),
    };

    let mut date_fields = date_part.split('-');
    let year: i32 = date_fields
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or_else(|| format!("invalid date: '{value}'"))?;
    let month: i32 = date_fields
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or_else(|| format!("invalid date: '{value}'"))?;
    let day: i32 = date_fields
        .next()
        .and_then(|part| part.parse().ok())
        .ok_or_else(|| format!("invalid date: '{value}'"))?;
    if date_fields.next().is_some() {
        return Err(format!("invalid date: '{value}'"));
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(format!("invalid date: '{value}'"));
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(month - 1) as usize]
        + i32::from(leap && month == 2);
    if day > days_in_month {
        return Err(format!("invalid date: '{value}'"));
    }

    let (hour, minute) = match time_part {
        None => (0, 0),
        Some(time) => {
            let mut fields = time.split(':');
            let hour: i32 = fields
                .next()
                .and_then(|part| part.parse().ok())
                .ok_or_else(|| format!("invalid time of day: '{value}'"))?;
            let minute: i32 = fields
                .next()
                .and_then(|part| part.parse().ok())
                .ok_or_else(|| format!("invalid time of day: '{value}'"))?;
            if fields.next().is_some() || !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
                return Err(format!("invalid time of day: '{value}'"));
            }
            (hour, minute)
        }
    };

    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = year - 1900;
    tm.tm_mon = month - 1;
    tm.tm_mday = day;
    tm.tm_hour = hour;
    tm.tm_min = minute;
    tm.tm_isdst = -1;
    let epoch = unsafe { libc::mktime(&mut tm) };
    if tm.tm_year != year - 1900
        || tm.tm_mon != month - 1
        || tm.tm_mday != day
        || tm.tm_hour != hour
        || tm.tm_min != minute
    {
        return Err(format!("invalid date: '{value}'"));
    }
    Ok(epoch)
}

pub fn parse_cutoff(value: &str, now_sec: i64) -> Result<i64, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("empty time filter".to_string());
    }
    let digits_end = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let unit = &value[digits_end..];
    if unit.is_empty() {
        let seconds: i64 = value
            .parse()
            .map_err(|_| format!("invalid time filter: '{value}'"))?;
        return Ok(now_sec.saturating_sub(seconds));
    }
    if !unit.contains('-') {
        let number: i64 = value[..digits_end]
            .parse()
            .map_err(|_| format!("invalid time filter: '{value}'"))?;
        let duration = number
            .checked_mul(duration_seconds(unit)?)
            .ok_or_else(|| "time filter overflow".to_string())?;
        return Ok(now_sec.saturating_sub(duration));
    }
    parse_datetime_threshold(value)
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
            .transpose()?;
        let newer = newer_than
            .map(|spec| parse_cutoff(spec, now_sec))
            .transpose()?;
        let size = size.map(SizeFilter::parse).transpose()?;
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
    fn parses_size_filters() {
        assert_eq!(
            SizeFilter::parse("+10M").unwrap(),
            SizeFilter::Greater(10 * 1024 * 1024)
        );
        assert_eq!(SizeFilter::parse("-1K").unwrap(), SizeFilter::Less(1024));
        assert_eq!(SizeFilter::parse("42B").unwrap(), SizeFilter::Exact(42));
        assert!(SizeFilter::parse("").is_err());
        assert!(SizeFilter::parse("+10Z").is_err());
        assert!(SizeFilter::parse("999999999999999999999T").is_err());
    }

    #[test]
    fn parses_cutoffs() {
        let now = 1_000_000i64;
        assert_eq!(parse_cutoff("2h", now).unwrap(), now - 7200);
        assert_eq!(parse_cutoff("10m", now).unwrap(), now - 600);
        assert_eq!(parse_cutoff("3d", now).unwrap(), now - 3 * 86400);
        assert_eq!(parse_cutoff("1w", now).unwrap(), now - 7 * 86400);
        assert_eq!(parse_cutoff("1M", now).unwrap(), now - 30 * 86400);
        assert_eq!(parse_cutoff("90", now).unwrap(), now - 90);
        assert!(parse_cutoff("", now).is_err());
        assert!(parse_cutoff("2q", now).is_err());
        assert!(parse_cutoff("2026-13-01", now).is_err());
        assert!(parse_cutoff("2026-02-30", now).is_err());
        assert!(parse_cutoff("2024-02-29", now).is_ok());
        assert!(parse_cutoff("2026-01-01T25:00", now).is_err());
    }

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
