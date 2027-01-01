// AC#1: snap lists every regular file at any depth, hidden and empty files too.
// Folders are not entries. On success it prints nothing on standard output
// and exits 0.

use std::fs;
use std::process::Command;

fn run_snap(dir: &std::path::Path, out: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .arg("snap")
        .arg(dir)
        .arg("-o")
        .arg(out)
        .output()
        .expect("failed to start snapdiff")
}

#[test]
fn snap_lists_hidden_empty_and_nested_files_and_omits_folders(
) -> Result<(), Box<dyn std::error::Error>> {
    let work = tempfile::tempdir()?;
    let dir = work.path().join("data");
    fs::create_dir_all(dir.join("a/b/c"))?;
    fs::create_dir_all(dir.join("emptydir"))?;
    fs::create_dir_all(dir.join(".hiddendir"))?;
    fs::write(dir.join("top.txt"), "hello")?;
    fs::write(dir.join(".hidden"), "secret")?;
    fs::write(dir.join("empty"), "")?;
    fs::write(dir.join("a/b/c/deep.txt"), "deep")?;
    fs::write(dir.join(".hiddendir/inner"), "x")?;
    fs::write(dir.join("a/.dot_empty"), "")?;

    let out_file = work.path().join("snap.json");
    let out = run_snap(&dir, &out_file);

    assert_eq!(out.status.code(), Some(0), "snap must exit 0");
    assert!(
        out.stdout.is_empty(),
        "snap must print nothing on stdout, got {:?}",
        String::from_utf8_lossy(&out.stdout)
    );

    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out_file)?)?;
    let files = json["files"].as_array().expect("files must be an array");
    let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();

    let expected = vec![
        ".hidden",
        ".hiddendir/inner",
        "a/.dot_empty",
        "a/b/c/deep.txt",
        "empty",
        "top.txt",
    ];
    assert_eq!(paths, expected, "all regular files and only those are listed");

    let empty = files.iter().find(|f| f["path"] == "empty").unwrap();
    assert_eq!(empty["size"], 0, "empty file has size 0");
    assert_eq!(
        empty["sha256"],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "empty file has the SHA-256 of empty content"
    );
    Ok(())
}

#[test]
fn snap_of_folder_with_only_folders_lists_no_entries() -> Result<(), Box<dyn std::error::Error>> {
    let work = tempfile::tempdir()?;
    let dir = work.path().join("data");
    fs::create_dir_all(dir.join("x/y"))?;
    fs::create_dir_all(dir.join(".z"))?;

    let out_file = work.path().join("snap.json");
    let out = run_snap(&dir, &out_file);

    assert_eq!(out.status.code(), Some(0), "snap must exit 0");
    assert!(out.stdout.is_empty(), "snap must print nothing on stdout");

    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&out_file)?)?;
    let files = json["files"].as_array().expect("files must be an array");
    assert!(files.is_empty(), "folders are not entries, got {:?}", files);
    Ok(())
}
