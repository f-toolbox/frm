use std::fs::{self, Metadata};
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;

use crate::cli::{Options, PromptMode};
use crate::filter::{EntryKind, Rule};

#[derive(Default)]
struct Stats {
    removed: usize,
    skipped: usize,
    declined: usize,
}

struct ProtectContext {
    home: Option<PathBuf>,
    cwd: Option<PathBuf>,
}

impl ProtectContext {
    fn new() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|path| fs::canonicalize(path).ok());
        let cwd = std::env::current_dir()
            .ok()
            .and_then(|path| fs::canonicalize(path).ok());
        Self { home, cwd }
    }

    fn protected_reason(&self, path: &Path, meta: &Metadata) -> Option<&'static str> {
        if meta.file_type().is_symlink() {
            return None;
        }
        let Ok(canonical) = fs::canonicalize(path) else {
            return None;
        };
        if canonical == Path::new("/") {
            return Some("filesystem root");
        }
        if let Some(home) = &self.home
            && (canonical == *home || home.starts_with(&canonical))
        {
            return Some("$HOME or an ancestor of $HOME");
        }
        if let Some(cwd) = &self.cwd
            && (canonical == *cwd || cwd.starts_with(&canonical))
        {
            return Some("the current working directory or an ancestor");
        }
        if meta.is_dir()
            && let Some(parent) = canonical.parent()
            && let Ok(parent_meta) = fs::metadata(parent)
            && parent_meta.dev() != meta.dev()
        {
            return Some("a mount point");
        }
        None
    }
}

#[derive(Default)]
struct Outcome {
    removed_any: bool,
    skipped_any: bool,
    declined_count: usize,
    skip_reason: Option<&'static str>,
    errors: Vec<String>,
}

impl Outcome {
    fn skip(&mut self, reason: &'static str) {
        self.skipped_any = true;
        self.skip_reason.get_or_insert(reason);
    }

    fn fail(&mut self, error: String) {
        self.errors.push(error);
    }
}

pub fn run(options: &Options) -> ExitCode {
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let rule = match Rule::build(
        options.older_than.as_deref(),
        options.newer_than.as_deref(),
        options.size.as_deref(),
        options.empty,
        &options.entry_types,
        now_sec,
    ) {
        Ok(rule) => rule,
        Err(error) => {
            eprintln!("frm: {error}");
            return ExitCode::FAILURE;
        }
    };
    let ctx = ProtectContext::new();

    if options.dry_run {
        return run_dry_run(options, &rule, &ctx);
    }

    let filter_active = rule.is_active();
    let mut stats = Stats::default();
    let mut errors = Vec::new();

    for path in &options.operands {
        let mut outcome = process_operand(path, options, &rule, filter_active, &ctx);
        let failed = !outcome.errors.is_empty();
        errors.append(&mut outcome.errors);
        if failed {
            continue;
        }
        if outcome.removed_any {
            stats.declined += outcome.declined_count;
            report_removed(options, path, &mut stats, false);
        } else if outcome.declined_count > 0 {
            stats.declined += outcome.declined_count;
            report_skipped(options, path, &mut stats, false, "declined");
        } else if outcome.skipped_any {
            report_skipped(
                options,
                path,
                &mut stats,
                false,
                outcome.skip_reason.unwrap_or("filtered"),
            );
        } else {
            report_skipped(options, path, &mut stats, false, "filtered");
        }
    }

    finish(options, errors, stats)
}

fn run_dry_run(options: &Options, rule: &Rule, ctx: &ProtectContext) -> ExitCode {
    let filter_active = rule.is_active();
    let mut stats = Stats::default();
    let mut errors = Vec::new();

    for path in &options.operands {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if options.mode == PromptMode::Force {
                    report_skipped(options, path, &mut stats, true, "not found");
                } else {
                    errors.push(format!("cannot remove '{}': {}", path.display(), error));
                }
                continue;
            }
            Err(error) => {
                errors.push(format!("cannot remove '{}': {}", path.display(), error));
                continue;
            }
        };
        let kind = EntryKind::from_meta(&meta);
        if !options.no_preserve_root
            && kind != EntryKind::Symlink
            && let Some(reason) = ctx.protected_reason(path, &meta)
        {
            errors.push(protected_error(path, reason));
            continue;
        }

        if kind == EntryKind::Directory {
            if filter_active {
                if !options.recursive {
                    if !options.dir {
                        errors.push(format!(
                            "cannot remove '{}': Is a directory",
                            path.display()
                        ));
                        continue;
                    }
                    if !rule.matches(kind, &meta, path) {
                        report_skipped(options, path, &mut stats, true, "filtered");
                        continue;
                    }
                    if !dir_is_empty(path) {
                        errors.push(format!(
                            "cannot remove '{}': Directory not empty",
                            path.display()
                        ));
                        continue;
                    }
                }
                report_removed(options, path, &mut stats, true);
            } else if !options.recursive {
                if !options.dir {
                    errors.push(format!(
                        "cannot remove '{}': Is a directory",
                        path.display()
                    ));
                    continue;
                }
                if !dir_is_empty(path) {
                    errors.push(format!(
                        "cannot remove '{}': Directory not empty",
                        path.display()
                    ));
                    continue;
                }
                report_removed(options, path, &mut stats, true);
            } else {
                report_removed(options, path, &mut stats, true);
            }
        } else if filter_active {
            if rule.matches(kind, &meta, path) {
                report_removed(options, path, &mut stats, true);
            } else {
                report_skipped(options, path, &mut stats, true, "filtered");
            }
        } else {
            report_removed(options, path, &mut stats, true);
        }
    }

    finish(options, errors, stats)
}

fn finish(options: &Options, errors: Vec<String>, stats: Stats) -> ExitCode {
    if options.json {
        for error in &errors {
            println!("{}", json!({ "event": "error", "message": error }));
        }
        println!(
            "{}",
            json!({
                "event": "summary",
                "removed": stats.removed,
                "skipped": stats.skipped,
                "declined": stats.declined,
                "failed": errors.len(),
                "dry_run": options.dry_run,
            })
        );
    } else {
        for error in &errors {
            eprintln!("frm: {error}");
        }
    }

    if errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn protected_error(path: &Path, reason: &str) -> String {
    format!(
        "refusing to remove protected path '{}': {} (use --no-preserve-root to override)",
        path.display(),
        reason
    )
}

fn report_removed(options: &Options, path: &Path, stats: &mut Stats, dry_run: bool) {
    stats.removed += 1;
    let event = if dry_run { "would_remove" } else { "removed" };
    if options.json {
        println!(
            "{}",
            json!({
                "event": event,
                "path": path.to_string_lossy(),
            })
        );
    } else if dry_run {
        println!("would remove '{}'", path.display());
    }
}

fn report_skipped(options: &Options, path: &Path, stats: &mut Stats, dry_run: bool, reason: &str) {
    stats.skipped += 1;
    let event = if dry_run { "would_skip" } else { "skipped" };
    if options.json {
        println!(
            "{}",
            json!({
                "event": event,
                "path": path.to_string_lossy(),
                "reason": reason,
            })
        );
    } else if dry_run {
        println!("would skip '{}' ({reason})", path.display());
    }
}

fn print_removed_entry(options: &Options, path: &Path, is_directory: bool) {
    if options.verbose && !options.json {
        if is_directory {
            println!("removed directory '{}'", path.display());
        } else {
            println!("removed '{}'", path.display());
        }
    }
}

fn confirm_removal(path: &Path, is_directory: bool) -> bool {
    let noun = if is_directory { "directory" } else { "file" };
    eprint!("frm: remove {noun} '{}'? ", path.display());
    let _ = io::stderr().flush();
    let mut answer = String::new();
    match io::stdin().read_line(&mut answer) {
        Ok(0) | Err(_) => false,
        Ok(_) => answer.trim_start().starts_with(['y', 'Y']),
    }
}

fn dir_is_empty(path: &Path) -> bool {
    let Ok(mut entries) = fs::read_dir(path) else {
        return false;
    };
    entries.next().is_none()
}

fn remove_file_or_ignore_missing(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn remove_paths_parallel(paths: &[PathBuf], threads: usize) -> Vec<(usize, io::Result<()>)> {
    if paths.is_empty() {
        return Vec::new();
    }
    let workers = threads.min(paths.len()).max(1);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(paths.len()));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= paths.len() {
                        break;
                    }
                    let result = remove_file_or_ignore_missing(&paths[index]);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results
}

fn execute_parallel_files(jobs: &[PathBuf], options: &Options, out: &mut Outcome) {
    let results = remove_paths_parallel(jobs, options.threads);
    for (index, result) in results {
        let path = &jobs[index];
        match result {
            Ok(()) => {
                out.removed_any = true;
                print_removed_entry(options, path, false);
            }
            Err(error) => out.fail(format!("cannot remove '{}': {}", path.display(), error)),
        }
    }
}

fn process_operand(
    path: &Path,
    options: &Options,
    rule: &Rule,
    filter_active: bool,
    ctx: &ProtectContext,
) -> Outcome {
    let mut out = Outcome::default();
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if options.mode == PromptMode::Force {
                out.skip("not found");
            } else {
                out.fail(format!("cannot remove '{}': {}", path.display(), error));
            }
            return out;
        }
        Err(error) => {
            out.fail(format!("cannot remove '{}': {}", path.display(), error));
            return out;
        }
    };
    let kind = EntryKind::from_meta(&meta);
    if !options.no_preserve_root
        && kind != EntryKind::Symlink
        && let Some(reason) = ctx.protected_reason(path, &meta)
    {
        out.fail(protected_error(path, reason));
        return out;
    }

    if filter_active {
        process_filtered_operand(path, meta, kind, &mut out, options, rule);
    } else {
        process_standard_operand(path, meta, kind, &mut out, options);
    }
    out
}

fn process_standard_operand(
    path: &Path,
    meta: Metadata,
    kind: EntryKind,
    out: &mut Outcome,
    options: &Options,
) {
    if kind == EntryKind::Directory {
        if !options.recursive {
            if !options.dir {
                out.fail(format!(
                    "cannot remove '{}': Is a directory",
                    path.display()
                ));
                return;
            }
            if options.mode == PromptMode::Interactive && !confirm_removal(path, true) {
                out.declined_count += 1;
                return;
            }
            match fs::remove_dir(path) {
                Ok(()) => {
                    out.removed_any = true;
                    print_removed_entry(options, path, true);
                }
                Err(error) => out.fail(format!("cannot remove '{}': {}", path.display(), error)),
            }
            return;
        }
        if options.mode == PromptMode::Interactive && !confirm_removal(path, true) {
            out.declined_count += 1;
            return;
        }
        remove_tree_standard(path, &meta, out, options);
    } else {
        if options.mode == PromptMode::Interactive && !confirm_removal(path, false) {
            out.declined_count += 1;
            return;
        }
        match remove_file_or_ignore_missing(path) {
            Ok(()) => {
                out.removed_any = true;
                print_removed_entry(options, path, false);
            }
            Err(error) => out.fail(format!("cannot remove '{}': {}", path.display(), error)),
        }
    }
}

fn remove_tree_standard(root: &Path, root_meta: &Metadata, out: &mut Outcome, options: &Options) {
    let root_dev = root_meta.dev();
    let mut file_jobs = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                out.fail(format!(
                    "cannot read directory '{}': {}",
                    dir.display(),
                    error
                ));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    out.fail(format!(
                        "cannot read directory '{}': {}",
                        dir.display(),
                        error
                    ));
                    continue;
                }
            };
            let child = entry.path();
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    out.fail(format!("cannot remove '{}': {}", child.display(), error));
                    continue;
                }
            };
            if file_type.is_dir() {
                let meta = match fs::symlink_metadata(&child) {
                    Ok(meta) => meta,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        out.fail(format!("cannot remove '{}': {}", child.display(), error));
                        continue;
                    }
                };
                if meta.dev() != root_dev {
                    if options.no_preserve_root {
                        // Explicit override allows crossing mount points.
                    } else if options.one_file_system {
                        out.skip("mount point");
                        continue;
                    } else {
                        out.fail(format!(
                            "refusing to remove mount point '{}' (use --one-file-system to skip or --no-preserve-root to override)",
                            child.display()
                        ));
                        out.skip("mount point");
                        continue;
                    }
                }
                if options.mode == PromptMode::Interactive && !confirm_removal(&child, true) {
                    out.declined_count += 1;
                    out.skip("declined");
                    continue;
                }
                dirs.push(child.clone());
                stack.push(child);
            } else {
                if options.mode == PromptMode::Interactive && !confirm_removal(&child, false) {
                    out.declined_count += 1;
                    out.skip("declined");
                    continue;
                }
                file_jobs.push(child);
            }
        }
    }

    execute_parallel_files(&file_jobs, options, out);

    let suppress_remaining = out.declined_count > 0 || out.skipped_any || !out.errors.is_empty();
    for dir in dirs.iter().rev() {
        match fs::remove_dir(dir) {
            Ok(()) => {
                out.removed_any = true;
                print_removed_entry(options, dir, true);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error)
                if suppress_remaining
                    && matches!(
                        error.raw_os_error(),
                        Some(libc::ENOTEMPTY) | Some(libc::EEXIST)
                    ) => {}
            Err(error) => {
                out.fail(format!(
                    "cannot remove directory '{}': {}",
                    dir.display(),
                    error
                ));
            }
        }
    }
}

fn process_filtered_operand(
    root: &Path,
    root_meta: Metadata,
    root_kind: EntryKind,
    out: &mut Outcome,
    options: &Options,
    rule: &Rule,
) {
    if root_kind != EntryKind::Directory {
        if rule.matches(root_kind, &root_meta, root) {
            if options.mode == PromptMode::Interactive && !confirm_removal(root, false) {
                out.declined_count += 1;
                return;
            }
            match remove_file_or_ignore_missing(root) {
                Ok(()) => {
                    out.removed_any = true;
                    print_removed_entry(options, root, false);
                }
                Err(error) => out.fail(format!("cannot remove '{}': {}", root.display(), error)),
            }
        } else {
            out.skip("filtered");
        }
        return;
    }

    if !options.recursive {
        if !options.dir {
            out.fail(format!(
                "cannot remove '{}': Is a directory",
                root.display()
            ));
            return;
        }
        if !rule.matches(root_kind, &root_meta, root) {
            out.skip("filtered");
            return;
        }
        if options.mode == PromptMode::Interactive && !confirm_removal(root, true) {
            out.declined_count += 1;
            return;
        }
        match fs::remove_dir(root) {
            Ok(()) => {
                out.removed_any = true;
                print_removed_entry(options, root, true);
            }
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(libc::ENOTEMPTY) | Some(libc::EEXIST)
                ) =>
            {
                out.skip("filtered");
            }
            Err(error) => out.fail(format!("cannot remove '{}': {}", root.display(), error)),
        }
        return;
    }

    let root_dev = root_meta.dev();
    let mut file_jobs = Vec::new();
    let mut dir_candidates = vec![(root.to_path_buf(), root_meta.clone())];
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                out.fail(format!(
                    "cannot read directory '{}': {}",
                    dir.display(),
                    error
                ));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    out.fail(format!(
                        "cannot read directory '{}': {}",
                        dir.display(),
                        error
                    ));
                    continue;
                }
            };
            let child = entry.path();
            let meta = match fs::symlink_metadata(&child) {
                Ok(meta) => meta,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    out.fail(format!("cannot remove '{}': {}", child.display(), error));
                    continue;
                }
            };
            let kind = EntryKind::from_meta(&meta);
            if kind == EntryKind::Directory {
                if meta.dev() != root_dev {
                    if options.no_preserve_root {
                        // Explicit override allows crossing mount points.
                    } else if options.one_file_system {
                        out.skip("mount point");
                        continue;
                    } else {
                        out.fail(format!(
                            "refusing to remove mount point '{}' (use --one-file-system to skip or --no-preserve-root to override)",
                            child.display()
                        ));
                        out.skip("mount point");
                        continue;
                    }
                }
                dir_candidates.push((child.clone(), meta));
                stack.push(child);
            } else if rule.matches(kind, &meta, &child) {
                if options.mode == PromptMode::Interactive && !confirm_removal(&child, false) {
                    out.declined_count += 1;
                    out.skip("declined");
                    continue;
                }
                file_jobs.push(child);
            } else {
                out.skip("filtered");
            }
        }
    }

    execute_parallel_files(&file_jobs, options, out);

    for (dir, meta) in dir_candidates.iter().rev() {
        if !rule.matches(EntryKind::Directory, meta, dir) {
            continue;
        }
        if !dir_is_empty(dir) {
            continue;
        }
        if options.mode == PromptMode::Interactive && !confirm_removal(dir, true) {
            out.declined_count += 1;
            out.skip("declined");
            continue;
        }
        match fs::remove_dir(dir) {
            Ok(()) => {
                out.removed_any = true;
                print_removed_entry(options, dir, true);
            }
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(libc::ENOTEMPTY) | Some(libc::EEXIST) | Some(libc::ENOENT)
                ) => {}
            Err(error) => out.fail(format!(
                "cannot remove directory '{}': {}",
                dir.display(),
                error
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("frm_ops_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn protected_paths_detect_root_home_and_cwd() {
        let dir = temp_dir("protect");
        let ctx = ProtectContext {
            home: Some(fs::canonicalize(&dir).unwrap()),
            cwd: Some(
                fs::canonicalize(dir.join("sub"))
                    .ok()
                    .unwrap_or_else(|| fs::canonicalize(&dir).unwrap()),
            ),
        };
        let meta = fs::symlink_metadata(&dir).unwrap();
        assert!(ctx.protected_reason(&dir, &meta).is_some());
        assert!(
            ctx.protected_reason(Path::new("/"), &fs::symlink_metadata("/").unwrap())
                .is_some()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_removal_deletes_files() {
        let dir = temp_dir("parallel");
        let mut paths = Vec::new();
        for i in 0..64 {
            let path = dir.join(format!("f{i}"));
            fs::write(&path, b"x").unwrap();
            paths.push(path);
        }
        let results = remove_paths_parallel(&paths, 8);
        assert_eq!(results.len(), 64);
        assert!(results.iter().all(|(_, result)| result.is_ok()));
        assert!(paths.iter().all(|path| !path.exists()));
        let _ = fs::remove_dir_all(&dir);
    }
}
