use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("frm_diff_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn dir(&self, relative: &str) -> PathBuf {
        let path = self.path.join(relative);
        fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    path: String,
    kind: String,
    mode: u32,
    target: Option<String>,
    content: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    entries: Vec<Entry>,
    hardlink_groups: Vec<Vec<String>>,
}

fn snapshot(root: &Path) -> Snapshot {
    let mut entries = Vec::new();
    let mut links: BTreeMap<(u64, u64), Vec<String>> = BTreeMap::new();
    walk(root, root, &mut entries, &mut links);
    let mut hardlink_groups: Vec<Vec<String>> = links
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    for group in &mut hardlink_groups {
        group.sort();
    }
    hardlink_groups.sort();
    Snapshot {
        entries,
        hardlink_groups,
    }
}

fn walk(
    root: &Path,
    dir: &Path,
    entries: &mut Vec<Entry>,
    links: &mut BTreeMap<(u64, u64), Vec<String>>,
) {
    let mut children: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let path = child.path();
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let meta = fs::symlink_metadata(&path).unwrap();
        let file_type = meta.file_type();
        let mode = meta.mode() & 0o7777;
        if file_type.is_dir() {
            entries.push(Entry {
                path: relative.clone(),
                kind: "dir".to_string(),
                mode,
                target: None,
                content: None,
            });
            walk(root, &path, entries, links);
        } else if file_type.is_symlink() {
            entries.push(Entry {
                path: relative,
                kind: "symlink".to_string(),
                mode,
                target: Some(fs::read_link(&path).unwrap().to_string_lossy().into_owned()),
                content: None,
            });
        } else if file_type.is_file() {
            if meta.nlink() > 1 {
                links
                    .entry((meta.dev(), meta.ino()))
                    .or_default()
                    .push(relative.clone());
            }
            entries.push(Entry {
                path: relative,
                kind: "file".to_string(),
                mode,
                target: None,
                content: Some(fs::read(&path).unwrap()),
            });
        } else {
            entries.push(Entry {
                path: relative,
                kind: "other".to_string(),
                mode,
                target: None,
                content: None,
            });
        }
    }
}

fn write_file(root: &Path, relative: &str, content: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn run_tool(tool: &str, args: &[String], cwd: &Path, input: Option<&[u8]>) -> Output {
    let mut command = Command::new(tool);
    command.args(args).current_dir(cwd);
    match input {
        Some(input) => {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            if let Err(error) = stdin.write_all(input) {
                assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
            }
            child.wait_with_output().unwrap()
        }
        None => command.output().unwrap(),
    }
}

fn compare(name: &str, prepare: impl Fn(&Path), args: &[&str], input: Option<&[u8]>) {
    let base = TestDir::new(name);
    let rm_root = base.dir("rm");
    let frm_root = base.dir("frm");
    prepare(&rm_root);
    prepare(&frm_root);

    let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    let rm_output = run_tool("rm", &args, &rm_root, input);
    let frm_output = run_tool(env!("CARGO_BIN_EXE_frm"), &args, &frm_root, input);

    assert_eq!(
        rm_output.status.code(),
        frm_output.status.code(),
        "status mismatch for {name}: rm={rm_output:?} frm={frm_output:?}"
    );
    assert_eq!(
        snapshot(&rm_root),
        snapshot(&frm_root),
        "tree mismatch for {name}"
    );
}

#[test]
fn remove_single_file() {
    compare(
        "single",
        |root| write_file(root, "a", b"payload"),
        &["a"],
        None,
    );
}

#[test]
fn remove_multiple_files() {
    compare(
        "multi",
        |root| {
            write_file(root, "a", b"a");
            write_file(root, "b", b"b");
            write_file(root, "c", b"c");
        },
        &["a", "b"],
        None,
    );
}

#[test]
fn missing_operand() {
    compare("missing", |_| {}, &["missing"], None);
}

#[test]
fn force_missing_operand() {
    compare("force_missing", |_| {}, &["-f", "missing"], None);
}

#[test]
fn force_removes_existing_and_ignores_missing() {
    compare(
        "force_mixed",
        |root| write_file(root, "a", b"a"),
        &["-f", "a", "missing"],
        None,
    );
}

#[test]
fn recursive_tree() {
    compare(
        "recursive_tree",
        |root| {
            write_file(root, "tree/a", b"a");
            write_file(root, "tree/sub/b", b"b");
            write_file(root, "keep", b"keep");
            symlink("../keep", root.join("tree/link")).unwrap();
            fs::set_permissions(root.join("tree/sub"), fs::Permissions::from_mode(0o750)).unwrap();
        },
        &["-r", "tree"],
        None,
    );
}

#[test]
fn directory_without_recursive_fails() {
    compare(
        "dir_no_r",
        |root| {
            write_file(root, "dir/file", b"x");
        },
        &["dir"],
        None,
    );
}

#[test]
fn dir_flag_empty_and_nonempty() {
    compare(
        "dir_empty",
        |root| {
            fs::create_dir(root.join("empty")).unwrap();
        },
        &["-d", "empty"],
        None,
    );
    compare(
        "dir_nonempty",
        |root| {
            write_file(root, "full/file", b"x");
        },
        &["-d", "full"],
        None,
    );
}

#[test]
fn interactive_decline_and_accept() {
    compare(
        "interactive_decline",
        |root| write_file(root, "a", b"a"),
        &["-i", "a"],
        Some(b"n\n"),
    );
    compare(
        "interactive_accept",
        |root| write_file(root, "a", b"a"),
        &["-i", "a"],
        Some(b"y\n"),
    );
}

#[test]
fn force_and_interactive_last_wins() {
    compare(
        "force_then_interactive",
        |root| write_file(root, "a", b"a"),
        &["-fi", "a"],
        Some(b"n\n"),
    );
    compare(
        "interactive_then_force",
        |root| write_file(root, "a", b"a"),
        &["-if", "a"],
        Some(b"n\n"),
    );
}

#[test]
fn symlink_operand_removes_link_only() {
    compare(
        "symlink_operand",
        |root| {
            write_file(root, "target/keep", b"keep");
            symlink("target", root.join("link")).unwrap();
        },
        &["-r", "link"],
        None,
    );
}

#[test]
fn double_dash_allows_dash_names() {
    compare(
        "dash_name",
        |root| write_file(root, "-n", b"dash"),
        &["--", "-n"],
        None,
    );
}

#[test]
fn recursive_interactive_decline_keeps_directory() {
    compare(
        "recursive_interactive_decline",
        |root| {
            write_file(root, "tree/a", b"a");
        },
        &["-ri", "tree"],
        Some(b"n\n"),
    );
}

#[test]
fn unfiltered_recursive_removes_everything() {
    compare(
        "recursive_full",
        |root| {
            write_file(root, "tree/a/one", b"1");
            write_file(root, "tree/b/two", b"2");
            fs::hard_link(root.join("tree/a/one"), root.join("tree/a/one_link")).unwrap();
        },
        &["-r", "tree"],
        None,
    );
}
