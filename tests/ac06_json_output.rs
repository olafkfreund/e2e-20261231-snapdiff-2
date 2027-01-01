// AC#6: With --json, diff prints one JSON object with exactly added, removed,
// changed, moved. `added`, `removed`, `changed` are sorted lists of paths and
// `moved` is a list of {"from": str, "to": str} sorted by `from`. All four are
// always there.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

fn snapshot(entries: &[(&str, &str)]) -> String {
    let files: Vec<Value> = entries
        .iter()
        .map(|(p, h)| json!({"path": p, "size": 3, "sha256": h}))
        .collect();
    serde_json::to_string(&json!({"version": 1, "files": files})).unwrap()
}

fn run_json(old: &Path, new: &Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .arg("diff")
        .arg(old)
        .arg(new)
        .arg("--json")
        .output()
        .expect("failed to run snapdiff");
    (
        out.status.code().expect("no exit code"),
        String::from_utf8(out.stdout).expect("stdout not utf-8"),
    )
}

#[test]
fn json_has_all_four_fields_empty_when_no_differences() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    let content = snapshot(&[("a.txt", &"1".repeat(64))]);
    std::fs::write(&old, &content)?;
    std::fs::write(&new, &content)?;

    let (code, stdout) = run_json(&old, &new);
    assert_eq!(code, 0, "no differences must exit 0");
    let v: Value = serde_json::from_str(&stdout)?;
    let obj = v.as_object().expect("output must be one JSON object");
    let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
    keys.sort();
    assert_eq!(keys, vec!["added", "changed", "moved", "removed"]);
    assert_eq!(v["added"], json!([]));
    assert_eq!(v["removed"], json!([]));
    assert_eq!(v["changed"], json!([]));
    assert_eq!(v["moved"], json!([]));
    Ok(())
}

#[test]
fn json_lists_are_sorted_and_moved_is_sorted_by_from() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    let h = |c: &str| c.repeat(64);

    std::fs::write(
        &old,
        snapshot(&[
            ("a.txt", &h("2")),
            ("b/old.txt", &h("6")),
            ("c.txt", &h("1")),
            ("r1.txt", &h("4")),
            ("r2.txt", &h("3")),
            ("y/old.txt", &h("5")),
        ]),
    )?;
    std::fs::write(
        &new,
        snapshot(&[
            ("B.txt", &h("9")),
            ("a.txt", &h("a")),
            ("b/new.txt", &h("6")),
            ("c.txt", &h("1")),
            ("n1.txt", &h("8")),
            ("n2.txt", &h("7")),
            ("y/new.txt", &h("5")),
        ]),
    )?;

    let (code, stdout) = run_json(&old, &new);
    assert_eq!(code, 1, "differences must exit 1");
    let v: Value = serde_json::from_str(&stdout)?;
    assert_eq!(v.as_object().unwrap().len(), 4, "exactly four fields");
    assert_eq!(v["added"], json!(["B.txt", "n1.txt", "n2.txt"]));
    assert_eq!(v["removed"], json!(["r1.txt", "r2.txt"]));
    assert_eq!(v["changed"], json!(["a.txt"]));
    assert_eq!(
        v["moved"],
        json!([
            {"from": "b/old.txt", "to": "b/new.txt"},
            {"from": "y/old.txt", "to": "y/new.txt"}
        ])
    );
    Ok(())
}

#[test]
fn json_keeps_all_four_fields_when_only_one_kind_differs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old.json");
    let new = dir.path().join("new.json");
    std::fs::write(&old, snapshot(&[]))?;
    std::fs::write(&new, snapshot(&[("only.txt", &"b".repeat(64))]))?;

    let (code, stdout) = run_json(&old, &new);
    assert_eq!(code, 1);
    let v: Value = serde_json::from_str(&stdout)?;
    assert_eq!(v["added"], json!(["only.txt"]));
    assert_eq!(v["removed"], json!([]));
    assert_eq!(v["changed"], json!([]));
    assert_eq!(v["moved"], json!([]));
    Ok(())
}
