// AC#12: Every error exits 2, prints a message on stderr and nothing on stdout.
// Errors: wrong or missing arguments; DIR that is not a folder; OLD that is not
// a snapshot file; a missing NEW; a snapshot that is not JSON, has a version
// other than 1, or lacks a field or has one of the wrong type; a FILE that
// cannot be written.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn scratch() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let p = std::env::temp_dir().join(format!("snapdiff_ac12_{}_{}", std::process::id(), n));
    fs::create_dir_all(&p).unwrap();
    p
}

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .args(args)
        .output()
        .expect("failed to run snapdiff")
}

fn assert_error(out: &Output) {
    assert_eq!(out.status.code(), Some(2), "exit code must be 2");
    assert!(out.stdout.is_empty(), "stdout must be empty on error");
    assert!(!out.stderr.is_empty(), "stderr must carry a message");
}

fn diff_with_old(content: &str) -> Output {
    let d = scratch();
    let old = d.join("old.json");
    fs::write(&old, content).unwrap();
    let new = d.join("folder");
    fs::create_dir(&new).unwrap();
    run(&["diff".as_ref(), old.as_os_str(), new.as_os_str()])
}

fn valid_snapshot() -> &'static str {
    r#"{"version": 1, "files": [{"path": "a.txt", "size": 1, "sha256": "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"}]}"#
}

#[test]
fn no_arguments_exits_2() {
    let out = run(&[]);
    assert_error(&out);
}

#[test]
fn unknown_command_exits_2() {
    let out = run(&["bogus".as_ref()]);
    assert_error(&out);
}

#[test]
fn snap_without_output_option_exits_2() {
    let d = scratch();
    let out = run(&["snap".as_ref(), d.as_os_str()]);
    assert_error(&out);
}

#[test]
fn diff_with_missing_new_argument_exits_2() {
    let d = scratch();
    let old = d.join("old.json");
    fs::write(&old, valid_snapshot()).unwrap();
    let out = run(&["diff".as_ref(), old.as_os_str()]);
    assert_error(&out);
}

#[test]
fn snap_dir_that_is_a_file_exits_2_and_creates_no_file() {
    let d = scratch();
    let not_dir = d.join("plain.txt");
    fs::write(&not_dir, "x").unwrap();
    let target = d.join("out.json");
    let out = run(&[
        "snap".as_ref(),
        not_dir.as_os_str(),
        "-o".as_ref(),
        target.as_os_str(),
    ]);
    assert_error(&out);
    assert!(!target.exists(), "FILE must not be created on failure");
}

#[test]
fn snap_dir_that_does_not_exist_exits_2() {
    let d = scratch();
    let missing = d.join("nope");
    let target = d.join("out.json");
    let out = run(&[
        "snap".as_ref(),
        missing.as_os_str(),
        "-o".as_ref(),
        target.as_os_str(),
    ]);
    assert_error(&out);
}

#[test]
fn snap_unwritable_file_exits_2() {
    let d = scratch();
    let dir = d.join("folder");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("a.txt"), "a").unwrap();
    let target: PathBuf = d.join("missing_parent").join("out.json");
    let out = run(&[
        "snap".as_ref(),
        dir.as_os_str(),
        "-o".as_ref(),
        target.as_os_str(),
    ]);
    assert_error(&out);
    assert!(!target.exists(), "FILE must not be created on failure");
}

#[test]
fn old_that_is_a_folder_exits_2() {
    let d = scratch();
    let old = d.join("oldfolder");
    fs::create_dir(&old).unwrap();
    let new = d.join("newfolder");
    fs::create_dir(&new).unwrap();
    let out = run(&["diff".as_ref(), old.as_os_str(), new.as_os_str()]);
    assert_error(&out);
}

#[test]
fn missing_new_exits_2() {
    let d = scratch();
    let old = d.join("old.json");
    fs::write(&old, valid_snapshot()).unwrap();
    let new: &Path = &d.join("does_not_exist");
    let out = run(&["diff".as_ref(), old.as_os_str(), new.as_os_str()]);
    assert_error(&out);
}

#[test]
fn snapshot_that_is_not_json_exits_2() {
    assert_error(&diff_with_old("this is not json"));
}

#[test]
fn snapshot_with_version_2_exits_2() {
    assert_error(&diff_with_old(r#"{"version": 2, "files": []}"#));
}

#[test]
fn snapshot_missing_version_exits_2() {
    assert_error(&diff_with_old(r#"{"files": []}"#));
}

#[test]
fn snapshot_missing_files_exits_2() {
    assert_error(&diff_with_old(r#"{"version": 1}"#));
}

#[test]
fn snapshot_entry_missing_sha256_exits_2() {
    assert_error(&diff_with_old(
        r#"{"version": 1, "files": [{"path": "a", "size": 1}]}"#,
    ));
}

#[test]
fn snapshot_entry_with_wrong_size_type_exits_2() {
    assert_error(&diff_with_old(
        r#"{"version": 1, "files": [{"path": "a", "size": "1", "sha256": "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb"}]}"#,
    ));
}

#[test]
fn snapshot_with_files_of_wrong_type_exits_2() {
    assert_error(&diff_with_old(r#"{"version": 1, "files": "none"}"#));
}

#[test]
fn snapshot_with_version_of_wrong_type_exits_2() {
    assert_error(&diff_with_old(r#"{"version": "1", "files": []}"#));
}

#[test]
fn valid_snapshot_is_not_an_error() {
    let out = diff_with_old(valid_snapshot());
    // The folder is empty, so a.txt is removed: exit 1, never 2.
    assert_eq!(out.status.code(), Some(1));
}
