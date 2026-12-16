use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, SystemTime};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("frm_test_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn file(&self, relative: &str, content: &[u8]) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut file = File::create(&path).unwrap();
        file.write_all(content).unwrap();
        path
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

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_frm"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute frm")
}

fn run_with_input(args: &[&str], cwd: &Path, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_frm"))
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn frm");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input)
        .or_else(|error| {
            if error.kind() == std::io::ErrorKind::BrokenPipe {
                Ok(())
            } else {
                Err(error)
            }
        })
        .expect("failed to write stdin");
    child.wait_with_output().expect("failed to wait for frm")
}

fn set_mtime(path: &Path, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn json_events(output: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("stdout line is not JSON"))
        .collect()
}

#[test]
fn removes_files_and_recursive_trees_without_following_symlinks() {
    let dir = TestDir::new("recursive");
    dir.file("single.txt", b"x");
    dir.file("tree/a.txt", b"a");
    dir.file("tree/sub/b.txt", b"b");
    let outside = dir.dir("outside");
    dir.file("outside/keep.txt", b"keep");
    symlink(&outside, dir.path.join("tree/link")).unwrap();

    let output = run(&["single.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("single.txt").exists());

    let output = run(&["-r", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("tree").exists());
    assert_eq!(
        fs::read(dir.path.join("outside/keep.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn symlink_operand_is_unlinked_not_followed() {
    let dir = TestDir::new("symlink_operand");
    let target = dir.dir("target");
    dir.file("target/keep.txt", b"keep");
    symlink(&target, dir.path.join("link")).unwrap();

    let output = run(&["-r", "link"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(fs::symlink_metadata(dir.path.join("link")).is_err());
    assert_eq!(fs::read(target.join("keep.txt")).unwrap(), b"keep");
}

#[test]
fn missing_operand_and_force_mode() {
    let dir = TestDir::new("missing");
    let output = run(&["missing"], &dir.path);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot remove"));

    let output = run(&["-f", "missing"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());

    let output = run(&["--json", "-f", "missing"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    let events = json_events(&output);
    assert_eq!(events[0]["event"], "skipped");
    assert_eq!(events[0]["reason"], "not found");
    assert_eq!(events.last().unwrap()["skipped"], 1);
}

#[test]
fn directory_requires_recursive_or_dir() {
    let dir = TestDir::new("dir_modes");
    dir.dir("nonempty");
    dir.file("nonempty/f", b"x");
    dir.dir("empty");

    let output = run(&["nonempty"], &dir.path);
    assert!(!output.status.success());
    assert!(dir.path.join("nonempty/f").exists());

    let output = run(&["-d", "nonempty"], &dir.path);
    assert!(!output.status.success());
    assert!(dir.path.join("nonempty/f").exists());

    let output = run(&["-d", "empty"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("empty").exists());
}

#[test]
fn interactive_decline_and_accept() {
    let dir = TestDir::new("interactive");
    dir.file("a.txt", b"a");
    dir.file("b.txt", b"b");

    let output = run_with_input(&["-i", "a.txt"], &dir.path, b"n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path.join("a.txt").exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("remove file 'a.txt'"), "{stderr}");

    let output = run_with_input(&["-i", "a.txt"], &dir.path, b"y\n");
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("a.txt").exists());

    let output = run_with_input(&["-i", "-f", "b.txt"], &dir.path, b"n\n");
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("b.txt").exists());
}

#[test]
fn verbose_and_json_events() {
    let dir = TestDir::new("verbose_json");
    dir.file("a.txt", b"a");
    dir.file("tree/b.txt", b"b");

    let output = run(&["-v", "a.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "removed 'a.txt'\n");

    let output = run(&["--json", "-r", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    let events = json_events(&output);
    assert_eq!(events[0]["event"], "removed");
    assert_eq!(events[0]["path"], "tree");
    assert_eq!(events.last().unwrap()["event"], "summary");
    assert_eq!(events.last().unwrap()["removed"], 1);
    assert_eq!(events.last().unwrap()["failed"], 0);
    assert!(!dir.path.join("tree").exists());
}

#[test]
fn dry_run_reports_without_changing_files() {
    let dir = TestDir::new("dry_run");
    dir.file("a.txt", b"a");
    dir.file("tree/b.txt", b"b");

    let output = run(&["--json", "--dry-run", "-r", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    let events = json_events(&output);
    assert_eq!(events[0]["event"], "would_remove");
    assert_eq!(events.last().unwrap()["dry_run"], true);
    assert!(dir.path.join("tree/b.txt").exists());

    let output = run(&["--dry-run", "a.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "would remove 'a.txt'\n"
    );
    assert!(dir.path.join("a.txt").exists());
}

#[test]
fn age_filters_select_entries() {
    let dir = TestDir::new("age_filters");
    let old = dir.file("old.txt", b"old");
    let fresh = dir.file("fresh.txt", b"fresh");
    set_mtime(&old, 1_600_000_000);
    set_mtime(&fresh, 2_000_000_000);

    let output = run(&["--older-than", "1d", "old.txt", "fresh.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!old.exists());
    assert!(fresh.exists());

    let old = dir.file("old2.txt", b"old");
    let fresh = dir.file("fresh2.txt", b"fresh");
    set_mtime(&old, 1_600_000_000);
    set_mtime(&fresh, 2_000_000_000);
    let output = run(&["--newer-than", "1d", "old2.txt", "fresh2.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(old.exists());
    assert!(!fresh.exists());
}

#[test]
fn size_and_type_filters_work_recursively() {
    let dir = TestDir::new("size_type_filters");
    dir.file("tree/small.txt", b"abc");
    dir.file("tree/big.txt", &[b'x'; 100]);
    dir.file("tree/sub/big.bin", &[b'y'; 200]);
    dir.dir("tree/empty_dir");

    let output = run(&["-r", "--size", "+50", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path.join("tree/small.txt").exists());
    assert!(!dir.path.join("tree/big.txt").exists());
    assert!(!dir.path.join("tree/sub/big.bin").exists());
    assert!(dir.path.join("tree/sub").exists());
    assert!(dir.path.join("tree/empty_dir").exists());

    let dir2 = TestDir::new("type_filters");
    dir2.file("tree/a.txt", b"a");
    dir2.file("tree/sub/b.txt", b"b");
    dir2.dir("tree/emptydir");
    let output = run(&["-r", "-t", "f", "tree"], &dir2.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir2.path.join("tree/a.txt").exists());
    assert!(!dir2.path.join("tree/sub/b.txt").exists());
    assert!(dir2.path.join("tree").is_dir());
    assert!(dir2.path.join("tree/sub").is_dir());
    assert!(dir2.path.join("tree/emptydir").is_dir());
}

#[test]
fn empty_filter_removes_empty_files_and_directories() {
    let dir = TestDir::new("empty_filter");
    dir.file("tree/empty.txt", b"");
    dir.file("tree/full.txt", b"data");
    dir.dir("tree/emptydir");

    let output = run(&["-r", "--empty", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("tree/empty.txt").exists());
    assert!(!dir.path.join("tree/emptydir").exists());
    assert_eq!(fs::read(dir.path.join("tree/full.txt")).unwrap(), b"data");
    assert!(dir.path.join("tree").is_dir());
}

#[test]
fn protected_paths_are_refused_unless_overridden() {
    let dir = TestDir::new("protected");
    dir.file("a.txt", b"a");

    let output = run(&["-r", "/"], &dir.path);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("refusing to remove protected"));
    assert!(Path::new("/").is_dir());

    let output = run(&["-r", "."], &dir.path);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("refusing to remove protected"));
    assert!(dir.path.join("a.txt").exists());

    let home = dir.dir("fake-home");
    let home_file = dir.file("fake-home/in-home.txt", b"h");
    let outside_cwd = dir.dir("cwd");
    let output = Command::new(env!("CARGO_BIN_EXE_frm"))
        .args(["-r", home.to_str().unwrap()])
        .env("HOME", &home)
        .current_dir(&outside_cwd)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(home_file.exists());

    let output = Command::new(env!("CARGO_BIN_EXE_frm"))
        .args(["-r", "--no-preserve-root", home.to_str().unwrap()])
        .env("HOME", &home)
        .current_dir(&outside_cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!home.exists());
}

#[test]
fn symlink_to_home_is_not_protected() {
    let dir = TestDir::new("symlink_home");
    let home = dir.dir("home");
    dir.file("home/file", b"x");
    symlink(&home, dir.path.join("home-link")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_frm"))
        .args(["home-link"])
        .env("HOME", &home)
        .current_dir(&dir.path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(fs::symlink_metadata(dir.path.join("home-link")).is_err());
    assert!(home.join("file").exists());
}

#[test]
fn read_only_file_removal_without_force() {
    let dir = TestDir::new("readonly");
    let file = dir.file("ro.txt", b"x");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    let output = run(&["ro.txt"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!file.exists());
}

#[test]
fn removes_many_files_in_parallel() {
    let dir = TestDir::new("parallel");
    for i in 0..200 {
        dir.file(&format!("tree/d{}/f{i}.tmp", i / 20), b"x");
    }
    let output = run(&["-r", "-j8", "tree"], &dir.path);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path.join("tree").exists());
}
