// AC#3: The files named on the command line (`FILE` of `-o`, `OLD`, `NEW`) are
// never counted as content of the folder, under any spelling of their path
// (plain, `./`, `..`, through a symbolic link), even when they lie inside it.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("failed to start snapdiff")
}

fn snapshot_paths(file: &Path) -> Vec<String> {
    let text = fs::read_to_string(file).expect("snapshot file must exist");
    let value: serde_json::Value = serde_json::from_str(&text).expect("snapshot must be JSON");
    value["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|e| e["path"].as_str().expect("path is a string").to_string())
        .collect()
}

#[test]
fn snap_output_file_inside_folder_is_excluded_under_every_spelling() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let dir = root.join("data");
    fs::create_dir_all(dir.join("sub"))?;
    fs::write(dir.join("a.txt"), "hello")?;
    // Link to the folder, used as a different spelling of the same place.
    symlink(&dir, root.join("link"))?;

    let dir_s = dir.to_str().unwrap();
    let cases: Vec<(&Path, Vec<String>, std::path::PathBuf)> = vec![
        // plain absolute
        (root.as_path(), vec!["snap".into(), dir_s.into(), "-o".into(), format!("{dir_s}/out1.json")], dir.join("out1.json")),
        // ./ prefix
        (dir.as_path(), vec!["snap".into(), ".".into(), "-o".into(), "./out2.json".into()], dir.join("out2.json")),
        // .. component
        (root.as_path(), vec!["snap".into(), "data".into(), "-o".into(), "data/sub/../out3.json".into()], dir.join("out3.json")),
        // folder given through a symlink, file through the real path
        (root.as_path(), vec!["snap".into(), "link".into(), "-o".into(), format!("{dir_s}/out4.json")], dir.join("out4.json")),
        // file through a symlink, folder through the real path
        (root.as_path(), vec!["snap".into(), "data".into(), "-o".into(), "link/out5.json".into()], dir.join("out5.json")),
    ];

    for (cwd, args, out) in cases {
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let res = run(cwd, &argv);
        assert_eq!(res.status.code(), Some(0), "snap {argv:?} failed: {}", String::from_utf8_lossy(&res.stderr));
        assert!(res.stdout.is_empty(), "snap must print nothing on stdout");
        let paths = snapshot_paths(&out);
        let name = out.file_name().unwrap().to_str().unwrap().to_string();
        assert!(!paths.contains(&name), "output file {name} must not list itself, got {paths:?}");
        assert!(paths.contains(&"a.txt".to_string()), "a.txt must be listed, got {paths:?}");
    }
    Ok(())
}

#[test]
fn snap_run_twice_does_not_list_earlier_output_as_its_own_content_of_same_file() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().canonicalize()?.join("data");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("a.txt"), "x")?;
    let out = dir.join("snap.json");
    for _ in 0..2 {
        let res = run(&dir, &["snap", ".", "-o", "./snap.json"]);
        assert_eq!(res.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&res.stderr));
    }
    assert_eq!(snapshot_paths(&out), vec!["a.txt".to_string()], "existing FILE must not be listed either");
    Ok(())
}

#[test]
fn diff_excludes_old_snapshot_lying_inside_new_folder() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let src = root.join("src");
    let inside = root.join("inside");
    fs::create_dir_all(&src)?;
    fs::create_dir_all(&inside)?;
    fs::write(src.join("a.txt"), "same")?;
    fs::write(inside.join("a.txt"), "same")?;
    symlink(&inside, root.join("link"))?;

    let res = run(&root, &["snap", "src", "-o", "snap.json"]);
    assert_eq!(res.status.code(), Some(0));
    fs::copy(root.join("snap.json"), inside.join("old.json"))?;

    let inside_s = inside.to_str().unwrap().to_string();
    let spellings: Vec<(String, String)> = vec![
        (format!("{inside_s}/old.json"), inside_s.clone()),
        ("inside/./old.json".into(), "./inside".into()),
        ("inside/../inside/old.json".into(), "inside/../inside".into()),
        ("link/old.json".into(), "inside".into()),
        ("inside/old.json".into(), "link".into()),
    ];
    for (old, new) in spellings {
        let res = run(&root, &["diff", &old, &new]);
        assert_eq!(
            res.status.code(),
            Some(0),
            "diff {old} {new} must see no differences; stdout: {} stderr: {}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );
        assert!(res.stdout.is_empty(), "no differences means no output, got {:?}", res.stdout);
    }
    Ok(())
}

#[test]
fn diff_still_reports_real_added_file_next_to_excluded_old_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let src = root.join("src");
    let inside = root.join("inside");
    fs::create_dir_all(&src)?;
    fs::create_dir_all(&inside)?;
    fs::write(src.join("a.txt"), "same")?;
    fs::write(inside.join("a.txt"), "same")?;
    fs::write(inside.join("b.txt"), "new")?;

    assert_eq!(run(&root, &["snap", "src", "-o", "snap.json"]).status.code(), Some(0));
    fs::copy(root.join("snap.json"), inside.join("old.json"))?;

    let res = run(&root, &["diff", "inside/./old.json", "inside"]);
    assert_eq!(res.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&res.stdout), "added: b.txt\n", "only b.txt differs; old.json is excluded");
    Ok(())
}
