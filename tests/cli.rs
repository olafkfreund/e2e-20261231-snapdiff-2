//! End-to-end tests: run the real `snapdiff` binary and check standard
//! output, standard error, exit codes and the files it writes (AC1-AC13).

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

/// Runs the binary with `args` in `cwd` (or the current directory).
fn run_in(cwd: Option<&Path>, args: &[&OsStr]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_snapdiff"));
    cmd.args(args);
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    cmd.output().expect("failed to start snapdiff")
}

/// Result of one run: exit code, stdout, stderr.
struct Run {
    code: i32,
    out: String,
    err: String,
}

fn snapdiff_in<S: AsRef<OsStr>>(cwd: Option<&Path>, args: &[S]) -> Run {
    let args: Vec<&OsStr> = args.iter().map(AsRef::as_ref).collect();
    let o = run_in(cwd, &args);
    Run {
        code: o.status.code().expect("terminated by signal"),
        out: String::from_utf8(o.stdout).expect("stdout is UTF-8"),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn snapdiff<S: AsRef<OsStr>>(args: &[S]) -> Run {
    snapdiff_in(None, args)
}

/// Asserts an error run: exit 2, empty stdout, a message on stderr.
#[track_caller]
fn assert_error(r: &Run) {
    assert_eq!(r.code, 2, "stdout: {:?}, stderr: {:?}", r.out, r.err);
    assert_eq!(r.out, "", "stdout must be empty on error");
    assert!(!r.err.trim().is_empty(), "stderr must carry a message");
}

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

struct Env {
    tmp: TempDir,
}

impl Env {
    fn new() -> Self {
        Env {
            tmp: tempfile::tempdir().unwrap(),
        }
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }
    /// Creates folder `rel` with the given files.
    fn dir(&self, rel: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = self.path(rel);
        fs::create_dir_all(&d).unwrap();
        for (p, c) in files {
            write(&d, p, c);
        }
        d
    }
}

/// `snap DIR -o FILE [extra...]`, asserting success.
#[track_caller]
fn snap_ok(dir: &Path, out: &Path, extra: &[&str]) {
    let mut args: Vec<&OsStr> = vec![
        "snap".as_ref(),
        dir.as_os_str(),
        "-o".as_ref(),
        out.as_os_str(),
    ];
    args.extend(extra.iter().map(|s| OsStr::new(*s)));
    let r = snapdiff(&args);
    assert_eq!((r.code, r.out.as_str()), (0, ""), "stderr: {}", r.err);
}

fn diff(old: &Path, new: &Path, extra: &[&str]) -> Run {
    let mut args: Vec<&OsStr> = vec!["diff".as_ref(), old.as_os_str(), new.as_os_str()];
    args.extend(extra.iter().map(|s| OsStr::new(*s)));
    snapdiff(&args)
}

fn load(p: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

fn paths(snapshot: &Value) -> Vec<String> {
    snapshot["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect()
}

/// True when the current user can read files without permission (root).
fn permissions_ignored(env: &Env) -> bool {
    let p = env.path("perm-probe");
    fs::write(&p, "x").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read(&p).is_ok();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
    fs::remove_file(&p).unwrap();
    readable
}

// ---------------------------------------------------------------- AC1

#[test]
fn ac1_snap_lists_every_regular_file_in_exact_format() {
    let env = Env::new();
    let d = env.dir(
        "d",
        &[
            ("a.txt", "hello"),
            ("B", "x"),
            (".hidden", "h"),
            ("empty", ""),
            ("a/b", "deep"),
            ("a/.git/config", "c"),
            ("z/y/x/w", "w"),
        ],
    );
    fs::create_dir_all(d.join("empty_dir/inner")).unwrap();
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);

    let v = load(&s);
    let obj = v.as_object().unwrap();
    let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["files", "version"]);
    assert_eq!(v["version"], 1);

    // Sorted by UTF-8 bytes: `.` < `B` < `a.txt` < `a/...`.
    assert_eq!(
        paths(&v),
        [
            ".hidden",
            "B",
            "a.txt",
            "a/.git/config",
            "a/b",
            "empty",
            "z/y/x/w"
        ]
    );
    for f in v["files"].as_array().unwrap() {
        let mut keys: Vec<&str> = f.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["path", "sha256", "size"]);
        let h = f["sha256"].as_str().unwrap();
        assert_eq!(h.len(), 64);
        assert!(
            h.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }
    let a = &v["files"][2];
    assert_eq!(a["size"], 5);
    assert_eq!(
        a["sha256"],
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    let e = &v["files"][5];
    assert_eq!(e["size"], 0);
    assert_eq!(
        e["sha256"],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn ac1_snap_replaces_existing_file() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let s = env.path("s.json");
    fs::write(&s, "old garbage").unwrap();
    snap_ok(&d, &s, &[]);
    assert_eq!(paths(&load(&s)), ["a"]);
}

#[test]
fn ac1_empty_folder_gives_empty_list() {
    let env = Env::new();
    let d = env.dir("d", &[]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    assert_eq!(load(&s)["files"], Value::Array(vec![]));
}

// ---------------------------------------------------------------- AC2

#[test]
fn ac2_symlinks_and_special_files_are_not_listed() {
    let env = Env::new();
    let outside = env.dir("outside", &[("secret", "s")]);
    let d = env.dir("d", &[("real", "r"), ("sub/f", "f")]);
    symlink(d.join("real"), d.join("to_file")).unwrap();
    symlink(&outside, d.join("to_dir")).unwrap();
    symlink(d.join("nowhere"), d.join("dangling")).unwrap();
    symlink(d.join("loop_b"), d.join("loop_a")).unwrap();
    symlink(d.join("loop_a"), d.join("loop_b")).unwrap();
    symlink(&d, d.join("sub/to_parent")).unwrap();
    let _sock = UnixListener::bind(d.join("sock")).unwrap();
    let fifo = d.join("fifo");
    let status = Command::new("mkfifo").arg(&fifo).status();
    let have_fifo = matches!(status, Ok(s) if s.success());

    let s = env.path("s.json");
    // A FIFO that was opened would block forever; the test finishing is
    // the proof it was not opened.
    snap_ok(&d, &s, &[]);
    assert_eq!(paths(&load(&s)), ["real", "sub/f"]);
    if have_fifo {
        assert!(fifo.exists());
    }

    // Same when scanning the folder during diff.
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (0, ""), "stderr: {}", r.err);
}

#[test]
fn ac2_symlinked_dir_on_command_line_is_followed() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let link = env.path("link");
    symlink(&d, &link).unwrap();
    let s = env.path("s.json");
    snap_ok(&link, &s, &[]);
    assert_eq!(paths(&load(&s)), ["a"]);

    let slink = env.path("slink.json");
    symlink(&s, &slink).unwrap();
    let r = diff(&slink, &link, &[]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));
}

// ---------------------------------------------------------------- AC3

#[test]
fn ac3_output_file_inside_folder_is_not_content() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1"), ("sub/b", "2")]);

    // Absolute path.
    let s = d.join("snap.json");
    snap_ok(&d, &s, &[]);
    assert_eq!(paths(&load(&s)), ["a", "sub/b"]);
    // Again, now that it exists.
    snap_ok(&d, &s, &[]);
    assert_eq!(paths(&load(&s)), ["a", "sub/b"]);

    // Other spellings, relative to the working directory.
    let r = snapdiff_in(Some(&d), &["snap", ".", "-o", "./sub/../snap.json"]);
    assert_eq!((r.code, r.out.as_str()), (0, ""), "stderr: {}", r.err);
    assert_eq!(paths(&load(&s)), ["a", "sub/b"]);
    let r = snapdiff_in(Some(&d.join("sub")), &["snap", "..", "-o", "../snap.json"]);
    assert_eq!(r.code, 0, "stderr: {}", r.err);
    assert_eq!(paths(&load(&s)), ["a", "sub/b"]);

    // Through a symlink to the folder.
    let link = env.path("link");
    symlink(&d, &link).unwrap();
    snap_ok(&d, &link.join("snap.json"), &[]);
    assert_eq!(paths(&load(&s)), ["a", "sub/b"]);
}

#[test]
fn ac3_old_and_new_snapshot_inside_folder_are_not_content() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let old = d.join("old.json");
    snap_ok(&d, &old, &[]);
    let r = diff(&old, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));

    let r = snapdiff_in(Some(&d), &["diff", "./old.json", "."]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));

    // A second snapshot file inside the folder, not named on the command
    // line, is ordinary content.
    let other = d.join("other.json");
    snap_ok(&d, &other, &[]);
    let r = diff(&old, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "added: other.json\n"));
    // `other.json` was made while `old.json` lay in the folder without
    // being named on that command line, so there it is content.
    let r = diff(&old, &other, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "added: old.json\n"));
}

// ---------------------------------------------------------------- AC4

#[test]
fn ac4_added_removed_changed_by_content_only() {
    let env = Env::new();
    let d = env.dir("d", &[("same", "s"), ("gone", "g"), ("edit", "e1")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);

    fs::remove_file(d.join("gone")).unwrap();
    write(&d, "edit", "e2");
    write(&d, "new", "n");
    // Rewrite with the same content and a new time; change permissions.
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(&d, "same", "s");
    fs::set_permissions(d.join("same"), fs::Permissions::from_mode(0o600)).unwrap();

    let r = diff(&s, &d, &[]);
    assert_eq!(r.code, 1);
    assert_eq!(r.out, "added: new\nremoved: gone\nchanged: edit\n");
}

#[test]
fn ac4_same_size_different_content_is_changed() {
    let env = Env::new();
    let d = env.dir("d", &[("f", "abc")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    write(&d, "f", "abd");
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "changed: f\n"));
}

// ---------------------------------------------------------------- AC5

#[test]
fn ac5_move_is_reported_as_moved() {
    let env = Env::new();
    let d = env.dir("d", &[("a/old", "content")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    fs::create_dir_all(d.join("b")).unwrap();
    fs::rename(d.join("a/old"), d.join("b/new")).unwrap();
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "moved: a/old -> b/new\n"));
}

#[test]
fn ac5_duplicates_pair_sorted_first_with_first() {
    let env = Env::new();
    let d = env.dir("d", &[("o1", "X"), ("o2", "X"), ("o3", "X")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    for f in ["o1", "o2", "o3"] {
        fs::remove_file(d.join(f)).unwrap();
    }
    write(&d, "n2", "X");
    write(&d, "n1", "X");
    let r = diff(&s, &d, &[]);
    assert_eq!(r.code, 1);
    assert_eq!(r.out, "removed: o3\nmoved: o1 -> n1\nmoved: o2 -> n2\n");

    // More new than old: the rest stay added.
    let d2 = env.dir("d2", &[("m", "Y")]);
    let s2 = env.path("s2.json");
    snap_ok(&d2, &s2, &[]);
    fs::remove_file(d2.join("m")).unwrap();
    write(&d2, "c", "Y");
    write(&d2, "a", "Y");
    write(&d2, "b", "Y");
    let r = diff(&s2, &d2, &[]);
    assert_eq!(r.out, "added: b\nadded: c\nmoved: m -> a\n");
}

#[test]
fn ac5_empty_files_are_never_paired() {
    let env = Env::new();
    let d = env.dir("d", &[("e1", "")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    fs::rename(d.join("e1"), d.join("e2")).unwrap();
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "added: e2\nremoved: e1\n"));
}

#[test]
fn ac5_copy_is_added_and_swap_is_two_changed() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "A"), ("b", "B")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);

    // Copy: source still there.
    write(&d, "copy", "A");
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "added: copy\n"));
    fs::remove_file(d.join("copy")).unwrap();

    // Swap.
    write(&d, "a", "B");
    write(&d, "b", "A");
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "changed: a\nchanged: b\n"));

    // A path in both with changed content is not a move source either.
    write(&d, "a", "new");
    write(&d, "b", "B");
    write(&d, "c", "A");
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str()), (1, "added: c\nchanged: a\n"));
}

// ---------------------------------------------------------------- AC6

#[test]
fn ac6_json_output_has_exactly_four_sorted_fields() {
    let env = Env::new();
    let d = env.dir(
        "d",
        &[
            ("r2", "r2"),
            ("r1", "r1"),
            ("c2", "c"),
            ("c1", "c"),
            ("mv_b", "MB"),
            ("mv_a", "MA"),
        ],
    );
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    fs::remove_file(d.join("r1")).unwrap();
    fs::remove_file(d.join("r2")).unwrap();
    write(&d, "c1", "c1!");
    write(&d, "c2", "c2!");
    write(&d, "a2", "a2");
    write(&d, "B", "B");
    write(&d, "a1", "a1");
    fs::rename(d.join("mv_b"), d.join("0")).unwrap();
    fs::rename(d.join("mv_a"), d.join("z")).unwrap();

    let r = diff(&s, &d, &["--json"]);
    assert_eq!(r.code, 1);
    assert!(r.out.ends_with('\n'));
    assert_eq!(
        r.out.trim_end().lines().count(),
        1,
        "one JSON object: {}",
        r.out
    );
    let v: Value = serde_json::from_str(&r.out).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["added", "changed", "moved", "removed"]);
    assert_eq!(v["added"], serde_json::json!(["B", "a1", "a2"]));
    assert_eq!(v["removed"], serde_json::json!(["r1", "r2"]));
    assert_eq!(v["changed"], serde_json::json!(["c1", "c2"]));
    assert_eq!(
        v["moved"],
        serde_json::json!([{"from": "mv_a", "to": "z"}, {"from": "mv_b", "to": "0"}])
    );
}

#[test]
fn ac6_json_without_differences_has_empty_lists() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    let r = diff(&s, &d, &["--json"]);
    assert_eq!(r.code, 0);
    let v: Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"added": [], "removed": [], "changed": [], "moved": []})
    );
}

// ---------------------------------------------------------------- AC7

#[test]
fn ac7_text_output_groups_in_order_and_nothing_else() {
    let env = Env::new();
    let d = env.dir("d", &[("m", "M"), ("r", "R"), ("c", "C"), ("sp ace", "S")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    fs::rename(d.join("m"), d.join("m2")).unwrap();
    fs::remove_file(d.join("r")).unwrap();
    write(&d, "c", "C2");
    write(&d, "sp ace", "S2");
    write(&d, "a b", "new");
    write(&d, "A", "new2");

    let r = diff(&s, &d, &[]);
    assert_eq!(r.code, 1);
    assert_eq!(
        r.out,
        "added: A\nadded: a b\nremoved: r\nchanged: c\nchanged: sp ace\nmoved: m -> m2\n"
    );
}

#[test]
fn ac7_no_differences_prints_nothing() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    let r = diff(&s, &d, &[]);
    assert_eq!((r.code, r.out.as_str(), r.err.as_str()), (0, "", ""));
}

// ---------------------------------------------------------------- AC8

#[test]
fn ac8_folder_and_snapshot_of_folder_give_same_result() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1"), ("b", "2"), ("x/y", "3"), ("e", "")]);
    let old = env.path("old.json");
    snap_ok(&d, &old, &[]);
    write(&d, "a", "changed");
    fs::rename(d.join("x/y"), d.join("x/z")).unwrap();
    fs::remove_file(d.join("b")).unwrap();
    write(&d, "n", "new");
    let new = env.path("new.json");
    snap_ok(&d, &new, &[]);

    for extra in [&[][..], &["--json"][..], &["--ignore", "x"][..]] {
        let a = diff(&old, &d, extra);
        let b = diff(&old, &new, extra);
        assert_eq!(a.code, 1);
        assert_eq!((a.code, &a.out), (b.code, &b.out), "extra: {extra:?}");
    }

    // Identical snapshots: exit 0.
    let r = diff(&new, &new, &[]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));
}

// ---------------------------------------------------------------- AC9

#[test]
fn ac9_name_patterns_match_at_any_depth() {
    let env = Env::new();
    let d = env.dir(
        "d",
        &[
            ("keep.txt", "k"),
            ("a.log", "l"),
            ("deep/er/b.log", "l"),
            (".hidden.log", "h"),
            ("node_modules/pkg/index.js", "j"),
            ("src/node_modules/x", "x"),
            ("LOG.LOG", "upper"),
            ("x.log.bak", "bak"),
        ],
    );
    let s = env.path("s.json");
    snap_ok(&d, &s, &["--ignore", "*.log", "--ignore", "node_modules"]);
    assert_eq!(paths(&load(&s)), ["LOG.LOG", "keep.txt", "x.log.bak"]);
}

#[test]
fn ac9_wildcards_and_literal_characters() {
    let env = Env::new();
    let d = env.dir(
        "d",
        &[
            ("a1", "1"),
            ("a22", "2"),
            ("a", "0"),
            ("[ab]", "br"),
            ("b", "b"),
            ("{x,y}", "cb"),
            ("x", "x"),
            ("!neg", "n"),
            ("neg", "n2"),
            ("back\\slash", "bs"),
            (".dot", "d"),
        ],
    );
    let s = env.path("s.json");
    snap_ok(
        &d,
        &s,
        &[
            "--ignore",
            "a?",
            "--ignore",
            "[ab]",
            "--ignore",
            "{x,y}",
            "--ignore",
            "!neg",
            "--ignore",
            "back\\slash",
            "--ignore",
            "?dot",
        ],
    );
    assert_eq!(paths(&load(&s)), ["a", "a22", "b", "neg", "x"]);

    // `*` matches a leading dot and an empty string; whole-name match.
    let s2 = env.path("s2.json");
    snap_ok(
        &d,
        &s2,
        &["--ignore", "*dot", "--ignore", "a*2", "--ignore", "ne"],
    );
    assert_eq!(
        paths(&load(&s2)),
        [
            "!neg",
            "[ab]",
            "a",
            "a1",
            "b",
            "back\\slash",
            "neg",
            "x",
            "{x,y}"
        ]
    );
}

#[test]
fn ac9_slash_patterns_match_relative_path_from_start() {
    let env = Env::new();
    let d = env.dir(
        "d",
        &[
            ("build/out", "o"),
            ("src/build/keep", "k"),
            ("docs/a.md", "a"),
            ("docs/sub/b.md", "b"),
            ("other/docs/c.md", "c"),
        ],
    );
    let s = env.path("s.json");
    snap_ok(&d, &s, &["--ignore", "build/out", "--ignore", "docs/*.md"]);
    assert_eq!(
        paths(&load(&s)),
        ["docs/sub/b.md", "other/docs/c.md", "src/build/keep"]
    );

    // `*` does not cross `/`; a folder match leaves out all below it.
    let s2 = env.path("s2.json");
    snap_ok(&d, &s2, &["--ignore", "*/sub", "--ignore", "src/*"]);
    assert_eq!(
        paths(&load(&s2)),
        ["build/out", "docs/a.md", "other/docs/c.md"]
    );
}

#[test]
fn ac9_case_sensitive() {
    let env = Env::new();
    let d = env.dir("d", &[("Readme", "r"), ("readme", "R")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &["--ignore", "readme"]);
    assert_eq!(paths(&load(&s)), ["Readme"]);
}

#[test]
fn ac9_invalid_patterns_are_errors() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let s = env.path("s.json");
    for pat in ["", "/a", "a/", "/", "a/b/"] {
        let r = snapdiff(&[
            OsStr::new("snap"),
            d.as_os_str(),
            OsStr::new("-o"),
            s.as_os_str(),
            OsStr::new("--ignore"),
            OsStr::new(pat),
        ]);
        assert_error(&r);
        assert!(!s.exists(), "pattern {pat:?} must not create FILE");
    }
    snap_ok(&d, &s, &[]);
    for pat in ["", "/a", "a/"] {
        assert_error(&diff(&s, &d, &["--ignore", pat]));
    }
}

// ---------------------------------------------------------------- AC10

#[test]
fn ac10_patterns_apply_to_both_sides_and_snapshot_entries() {
    let env = Env::new();
    let d = env.dir("d", &[("keep", "k"), ("x.tmp", "t"), ("cache/a", "a")]);
    let old = env.path("old.json");
    snap_ok(&d, &old, &[]); // recorded without patterns
    assert_eq!(paths(&load(&old)), ["cache/a", "keep", "x.tmp"]);

    fs::remove_file(d.join("x.tmp")).unwrap();
    write(&d, "cache/a", "changed");
    write(&d, "cache/b", "b");
    write(&d, "y.tmp", "y");
    write(&d, "keep", "k2");

    let ign = ["--ignore", "*.tmp", "--ignore", "cache"];
    let r = diff(&old, &d, &ign);
    assert_eq!((r.code, r.out.as_str()), (1, "changed: keep\n"));

    let new = env.path("new.json");
    snap_ok(&d, &new, &[]);
    let r = diff(&old, &new, &ign);
    assert_eq!((r.code, r.out.as_str()), (1, "changed: keep\n"));

    // A snapshot made with patterns does not remember them.
    let filtered = env.path("filtered.json");
    snap_ok(&d, &filtered, &ign);
    let r = diff(&filtered, &d, &[]);
    assert_eq!(r.code, 1);
    assert_eq!(r.out, "added: cache/a\nadded: cache/b\nadded: y.tmp\n");

    // Only differences in ignored files: exit 0.
    write(&d, "keep", "k");
    let r = diff(&old, &d, &ign);
    assert_eq!((r.code, r.out.as_str()), (0, ""));
}

#[test]
fn ac10_slash_pattern_applies_to_snapshot_entries() {
    let env = Env::new();
    let d = env.dir("d", &[("a/b/c", "1"), ("a/x", "2"), ("q/b/c", "3")]);
    let old = env.path("old.json");
    snap_ok(&d, &old, &[]);
    let empty = env.dir("empty", &[]);
    let r = diff(&old, &empty, &["--ignore", "a/b"]);
    assert_eq!(
        (r.code, r.out.as_str()),
        (1, "removed: a/x\nremoved: q/b/c\n")
    );
}

// ---------------------------------------------------------------- AC11

#[test]
fn ac11_unreadable_file_is_error_naming_it() {
    let env = Env::new();
    if permissions_ignored(&env) {
        return;
    }
    let d = env.dir("d", &[("ok", "1"), ("secret_file", "2")]);
    let secret = d.join("secret_file");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let s = env.path("s.json");
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        s.as_os_str(),
    ]);
    let r2 = diff(&s, &d, &[]);
    // Ignored: not opened, no error.
    let s3 = env.path("s3.json");
    let r3 = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        s3.as_os_str(),
        OsStr::new("--ignore"),
        OsStr::new("secret_*"),
    ]);
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();

    assert_error(&r);
    assert!(r.err.contains("secret_file"), "stderr: {}", r.err);
    assert!(!s.exists());
    assert_error(&r2);
    assert_eq!(r3.code, 0, "stderr: {}", r3.err);
    assert_eq!(paths(&load(&s3)), ["ok"]);
}

#[test]
fn ac11_unlistable_folder_is_error_naming_it() {
    let env = Env::new();
    if permissions_ignored(&env) {
        return;
    }
    let d = env.dir("d", &[("ok", "1"), ("locked_dir/f", "2")]);
    let locked = d.join("locked_dir");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let s = env.path("s.json");
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        s.as_os_str(),
    ]);
    let s2 = env.path("s2.json");
    let r2 = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        s2.as_os_str(),
        OsStr::new("--ignore"),
        OsStr::new("locked_dir"),
    ]);
    // DIR itself unlistable.
    let s3 = env.path("s3.json");
    let r3 = snapdiff(&[
        OsStr::new("snap"),
        locked.as_os_str(),
        OsStr::new("-o"),
        s3.as_os_str(),
    ]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    assert_error(&r);
    assert!(r.err.contains("locked_dir"), "stderr: {}", r.err);
    assert!(!s.exists());
    assert_eq!(r2.code, 0, "stderr: {}", r2.err);
    assert_eq!(paths(&load(&s2)), ["ok"]);
    assert_error(&r3);
    assert!(r3.err.contains("locked_dir"), "stderr: {}", r3.err);
    assert!(!s3.exists());
}

#[test]
fn ac11_non_utf8_name_is_error_unless_ignored() {
    let env = Env::new();
    let d = env.dir("d", &[("ok", "1")]);
    let bad = d.join(OsStr::from_bytes(b"bad\xffname"));
    if fs::write(&bad, "x").is_err() {
        // The file system refuses non-UTF-8 names; nothing to test.
        return;
    }
    let s = env.path("s.json");
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        s.as_os_str(),
    ]);
    assert_error(&r);
    assert!(!s.exists());

    snap_ok(&d, &s, &["--ignore", "bad*"]);
    assert_eq!(paths(&load(&s)), ["ok"]);
    assert_error(&diff(&s, &d, &[]));
    let r = diff(&s, &d, &["--ignore", "bad*"]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));

    // A non-UTF-8 folder name too.
    fs::remove_file(&bad).unwrap();
    let bad_dir = d.join(OsStr::from_bytes(b"dir\xfe"));
    fs::create_dir(&bad_dir).unwrap();
    assert_error(&diff(&s, &d, &[]));
    let r = diff(&s, &d, &["--ignore", "dir?"]);
    assert_eq!((r.code, r.out.as_str()), (0, ""));
}

// ---------------------------------------------------------------- AC12

#[test]
fn ac12_wrong_or_missing_arguments_exit_2() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let s = env.path("s.json");
    snap_ok(&d, &s, &[]);
    let (d, s) = (d.to_str().unwrap(), s.to_str().unwrap());
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["bogus"],
        vec!["snap"],
        vec!["snap", d],
        vec!["snap", "-o", s],
        vec!["snap", d, "-o"],
        vec!["snap", d, "-o", s, "extra"],
        vec!["snap", d, "-o", s, "--json"],
        vec!["snap", d, "-o", s, "--ignore"],
        vec!["diff"],
        vec!["diff", s],
        vec!["diff", s, d, "extra"],
        vec!["diff", s, d, "--nope"],
        vec!["diff", s, d, "-o", s],
    ];
    for args in cases {
        let r = snapdiff(&args);
        assert_eq!(r.code, 2, "args: {args:?}");
        assert_eq!(r.out, "", "args: {args:?}");
        assert!(!r.err.is_empty(), "args: {args:?}");
    }
}

#[test]
fn ac12_help_and_version_exit_0() {
    let r = snapdiff(&["--help"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("snap") && r.out.contains("diff"));
    let r = snapdiff(&["--version"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn ac12_dir_not_a_folder_and_bad_snapshot_files() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let good = env.path("good.json");
    snap_ok(&d, &good, &[]);
    let missing = env.path("missing");
    let file = d.join("a");
    let out = env.path("out.json");

    // DIR that is not a folder.
    for dir in [&file, &missing] {
        let r = snapdiff(&[
            OsStr::new("snap"),
            dir.as_os_str(),
            OsStr::new("-o"),
            out.as_os_str(),
        ]);
        assert_error(&r);
        assert!(!out.exists());
    }

    let h = "0".repeat(64);
    let bad_contents = [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"version": 2, "files": []}"#,
        r#"{"version": "1", "files": []}"#,
        r#"{"version": 1}"#,
        r#"{"files": []}"#,
        r#"{"version": 1, "files": {}}"#,
        &format!(r#"{{"version": 1, "files": [{{"size": 1, "sha256": "{h}"}}]}}"#),
        &format!(r#"{{"version": 1, "files": [{{"path": "a", "sha256": "{h}"}}]}}"#),
        r#"{"version": 1, "files": [{"path": "a", "size": 1}]}"#,
        &format!(r#"{{"version": 1, "files": [{{"path": 1, "size": 1, "sha256": "{h}"}}]}}"#),
        &format!(r#"{{"version": 1, "files": [{{"path": "a", "size": "1", "sha256": "{h}"}}]}}"#),
        &format!(r#"{{"version": 1, "files": [{{"path": "a", "size": -1, "sha256": "{h}"}}]}}"#),
        r#"{"version": 1, "files": [{"path": "a", "size": 1, "sha256": 5}]}"#,
    ];
    for (i, content) in bad_contents.iter().enumerate() {
        let bad = env.path(&format!("bad{i}.json"));
        fs::write(&bad, content).unwrap();
        let r = diff(&bad, &d, &[]);
        assert_error(&r);
        assert!(r.err.contains(&format!("bad{i}.json")), "stderr: {}", r.err);
        // Also as NEW.
        assert_error(&diff(&good, &bad, &[]));
    }

    // OLD that is a folder or missing; NEW missing.
    assert_error(&diff(&d, &d, &[]));
    assert_error(&diff(&missing, &d, &[]));
    let r = diff(&good, &missing, &[]);
    assert_error(&r);
    assert!(r.err.contains("missing"), "stderr: {}", r.err);
    // Errors win even with --json.
    assert_error(&diff(&missing, &d, &["--json"]));
}

#[test]
fn ac12_unwritable_output_is_error() {
    let env = Env::new();
    let d = env.dir("d", &[("a", "1")]);
    let out = env.path("no/such/dir/s.json");
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        out.as_os_str(),
    ]);
    assert_error(&r);
    assert!(!out.exists());

    // FILE that is a folder.
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        d.as_os_str(),
    ]);
    assert_error(&r);
    assert!(d.is_dir());
}

// ---------------------------------------------------------------- AC13

#[test]
fn ac13_failed_snap_creates_nothing_and_keeps_existing_file() {
    let env = Env::new();
    let missing = env.path("missing");
    let out = env.path("s.json");

    let r = snapdiff(&[
        OsStr::new("snap"),
        missing.as_os_str(),
        OsStr::new("-o"),
        out.as_os_str(),
    ]);
    assert_error(&r);
    assert!(!out.exists());

    fs::write(&out, "old content").unwrap();
    let r = snapdiff(&[
        OsStr::new("snap"),
        missing.as_os_str(),
        OsStr::new("-o"),
        out.as_os_str(),
    ]);
    assert_error(&r);
    assert_eq!(fs::read_to_string(&out).unwrap(), "old content");

    // Failure in the middle of a scan (bad pattern / non-UTF-8 name)
    // leaves the existing file alone too, and leaves no temp files.
    let d = env.dir("d", &[("a", "1")]);
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        out.as_os_str(),
        OsStr::new("--ignore"),
        OsStr::new("/bad"),
    ]);
    assert_error(&r);
    assert_eq!(fs::read_to_string(&out).unwrap(), "old content");

    if fs::write(d.join(OsStr::from_bytes(b"\xff")), "x").is_ok() {
        let r = snapdiff(&[
            OsStr::new("snap"),
            d.as_os_str(),
            OsStr::new("-o"),
            out.as_os_str(),
        ]);
        assert_error(&r);
        assert_eq!(fs::read_to_string(&out).unwrap(), "old content");
    }

    let mut names: Vec<String> = fs::read_dir(env.tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["d", "s.json"]);
}

#[test]
fn ac13_unreadable_file_mid_scan_keeps_existing_output() {
    let env = Env::new();
    if permissions_ignored(&env) {
        return;
    }
    let d = env.dir("d", &[("a", "1"), ("b", "2")]);
    let out = env.path("s.json");
    fs::write(&out, "keep me").unwrap();
    fs::set_permissions(d.join("b"), fs::Permissions::from_mode(0o000)).unwrap();
    let r = snapdiff(&[
        OsStr::new("snap"),
        d.as_os_str(),
        OsStr::new("-o"),
        out.as_os_str(),
    ]);
    fs::set_permissions(d.join("b"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_error(&r);
    assert_eq!(fs::read_to_string(&out).unwrap(), "keep me");
}
