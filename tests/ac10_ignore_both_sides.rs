// AC#10: In diff, patterns apply to both sides, also to entries of snapshot
// files. A snapshot does not remember the patterns it was made with.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn snapdiff(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .args(args)
        .output()
        .expect("failed to run snapdiff")
}

fn write_snapshot(path: &Path, entries: &[(&str, u64, &str)]) {
    let files: Vec<String> = entries
        .iter()
        .map(|(p, s, h)| format!("{{\"path\":\"{}\",\"size\":{},\"sha256\":\"{}\"}}", p, s, h))
        .collect();
    let body = format!("{{\"version\":1,\"files\":[{}]}}", files.join(","));
    fs::write(path, body).unwrap();
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn ignore_filters_entries_of_both_snapshot_files() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    // OLD has a.log (only there) and x.log (changed); NEW has b.log (only there).
    write_snapshot(&old, &[("a.log", 1, HASH_A), ("keep.txt", 1, HASH_A), ("x.log", 1, HASH_A)]);
    write_snapshot(&new, &[("b.log", 1, HASH_B), ("keep.txt", 1, HASH_A), ("x.log", 1, HASH_B)]);
    let (o, n) = (old.to_str().unwrap(), new.to_str().unwrap());

    let plain = snapdiff(&["diff", o, n]);
    assert_eq!(plain.status.code(), Some(1), "differences expected without --ignore");

    let filtered = snapdiff(&["diff", o, n, "--ignore", "*.log"]);
    assert_eq!(filtered.status.code(), Some(0), "all differences are ignored on both sides");
    assert_eq!(stdout(&filtered), "", "nothing printed when everything differing is ignored");
    Ok(())
}

#[test]
fn ignore_applies_to_only_one_side_entries_in_json() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    write_snapshot(&old, &[("only_old.tmp", 1, HASH_A), ("gone.txt", 1, HASH_B)]);
    write_snapshot(&new, &[("only_new.tmp", 1, HASH_A), ("fresh.txt", 1, HASH_A)]);

    let out = snapdiff(&[
        "diff",
        old.to_str().unwrap(),
        new.to_str().unwrap(),
        "--json",
        "--ignore",
        "*.tmp",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_str(&stdout(&out))?;
    assert_eq!(v["added"], serde_json::json!(["fresh.txt"]));
    assert_eq!(v["removed"], serde_json::json!(["gone.txt"]));
    assert_eq!(v["changed"], serde_json::json!([]));
    assert_eq!(v["moved"], serde_json::json!([]));
    Ok(())
}

#[test]
fn path_pattern_and_folder_pattern_apply_to_snapshot_entries() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    write_snapshot(&old, &[("build/deep/out.bin", 1, HASH_A), ("src/a.rs", 1, HASH_A)]);
    write_snapshot(&new, &[("build/deep/out.bin", 1, HASH_B), ("src/a.rs", 1, HASH_A)]);
    let (o, n) = (old.to_str().unwrap(), new.to_str().unwrap());

    let without = snapdiff(&["diff", o, n]);
    assert_eq!(stdout(&without), "changed: build/deep/out.bin\n");

    let by_name = snapdiff(&["diff", o, n, "--ignore", "build"]);
    assert_eq!(by_name.status.code(), Some(0), "folder name match leaves out everything in it");
    assert_eq!(stdout(&by_name), "");

    let by_path = snapdiff(&["diff", o, n, "--ignore", "build/*"]);
    assert_eq!(by_path.status.code(), Some(0), "path pattern with / matches folder, leaving out its content");
    assert_eq!(stdout(&by_path), "");
    Ok(())
}

#[test]
fn snapshot_does_not_remember_ignore_patterns() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let tree = dir.path().join("tree");
    fs::create_dir(&tree)?;
    fs::write(tree.join("keep.txt"), "keep")?;
    fs::write(tree.join("skip.tmp"), "skip")?;
    let snap = dir.path().join("snap.json");

    let made = snapdiff(&[
        "snap",
        tree.to_str().unwrap(),
        "-o",
        snap.to_str().unwrap(),
        "--ignore",
        "*.tmp",
    ]);
    assert_eq!(made.status.code(), Some(0));

    // The snapshot holds exactly the fields version and files.
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&snap)?)?;
    let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, vec!["files", "version"], "no pattern field stored");

    // Without --ignore, diff against the folder sees skip.tmp as added.
    let out = snapdiff(&["diff", snap.to_str().unwrap(), tree.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "added: skip.tmp\n");

    // With --ignore given to diff, the folder side is filtered too.
    let out = snapdiff(&[
        "diff",
        snap.to_str().unwrap(),
        tree.to_str().unwrap(),
        "--ignore",
        "*.tmp",
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stdout(&out), "");
    Ok(())
}
