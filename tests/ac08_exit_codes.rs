// AC#8: `diff` exits 0 when there are no differences and 1 when there are.
// Comparing with a folder gives the same result as comparing with a snapshot
// of that folder.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .args(args)
        .output()
        .expect("failed to start snapdiff")
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn snap(dir: &Path, out: &Path) {
    let o = run(&["snap", s(dir), "-o", s(out)]);
    assert_eq!(o.status.code(), Some(0), "snap must exit 0");
}

#[test]
fn diff_exits_0_and_prints_nothing_when_no_differences() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir)?;
    fs::write(dir.join("a.txt"), "hello")?;
    let old = tmp.path().join("old.json");
    snap(&dir, &old);

    let o = run(&["diff", s(&old), s(&dir)]);
    assert_eq!(o.status.code(), Some(0), "no differences must exit 0");
    assert!(o.stdout.is_empty(), "no differences must print nothing");
    Ok(())
}

#[test]
fn diff_exits_1_when_there_are_differences() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir)?;
    fs::write(dir.join("a.txt"), "hello")?;
    let old = tmp.path().join("old.json");
    snap(&dir, &old);
    fs::write(dir.join("b.txt"), "new file")?;

    let o = run(&["diff", s(&old), s(&dir)]);
    assert_eq!(o.status.code(), Some(1), "differences must exit 1");
    assert!(!o.stdout.is_empty(), "differences must be printed");
    Ok(())
}

#[test]
fn folder_and_its_snapshot_give_same_exit_code_and_output() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir)?;
    fs::write(dir.join("a.txt"), "hello")?;
    fs::write(dir.join("c.txt"), "same")?;
    let old = tmp.path().join("old.json");
    snap(&dir, &old);

    fs::write(dir.join("a.txt"), "changed")?;
    fs::write(dir.join("d.txt"), "added")?;
    fs::remove_file(dir.join("c.txt"))?;
    let new = tmp.path().join("new.json");
    snap(&dir, &new);

    let with_folder = run(&["diff", s(&old), s(&dir)]);
    let with_snapshot = run(&["diff", s(&old), s(&new)]);
    assert_eq!(with_folder.status.code(), Some(1));
    assert_eq!(with_snapshot.status.code(), Some(1));
    assert_eq!(
        with_folder.stdout, with_snapshot.stdout,
        "folder and snapshot of it must give the same result"
    );

    // Identical comparison: folder vs its own snapshot exits 0 both ways.
    let same_folder = run(&["diff", s(&new), s(&dir)]);
    let same_snapshot = run(&["diff", s(&new), s(&new)]);
    assert_eq!(same_folder.status.code(), Some(0));
    assert_eq!(same_snapshot.status.code(), Some(0));
    Ok(())
}
