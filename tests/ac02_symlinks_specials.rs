// AC#2: Symbolic links are neither followed nor listed; sockets, pipes,
// devices are not listed or opened. `snap` still succeeds.

use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Command;

use snapdiff::pattern::IgnoreSet;
use snapdiff::scan::{Exclusions, scan};
use snapdiff::snapshot::Snapshot;

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn listed(root: &Path) -> Vec<String> {
    let snap = scan(root, &IgnoreSet::default(), &Exclusions::default()).unwrap();
    snap.files.iter().map(|f| f.path.clone()).collect()
}

#[test]
fn symlinks_of_every_kind_are_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret", "s");
    write(root, "real", "r");
    symlink(root.join("real"), root.join("to_file")).unwrap();
    symlink(outside.path(), root.join("to_dir")).unwrap();
    symlink(root.join("nowhere"), root.join("dangling")).unwrap();
    symlink(root.join("loop_b"), root.join("loop_a")).unwrap();
    symlink(root.join("loop_a"), root.join("loop_b")).unwrap();
    symlink(root, root.join("self")).unwrap();

    assert_eq!(listed(root), vec!["real".to_string()]);
}

#[test]
fn sockets_and_fifos_are_not_listed_and_scan_does_not_block() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "f", "x");
    let _sock = UnixListener::bind(root.join("sock")).unwrap();
    let fifo_made = Command::new("mkfifo")
        .arg(root.join("fifo"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    assert_eq!(listed(root), vec!["f".to_string()]);
    if fifo_made {
        assert!(root.join("fifo").exists(), "fifo should still exist");
    }
}

#[test]
fn snap_command_succeeds_and_omits_links_and_specials() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("d");
    write(&root, "real", "r");
    symlink(root.join("real"), root.join("link")).unwrap();
    symlink(root.join("nowhere"), root.join("dangling")).unwrap();
    let _sock = UnixListener::bind(root.join("sock")).unwrap();
    let _ = Command::new("mkfifo").arg(root.join("fifo")).status();
    let out = tmp.path().join("s.json");

    let status = Command::new(env!("CARGO_BIN_EXE_snapdiff"))
        .arg("snap")
        .arg(&root)
        .arg("-o")
        .arg(&out)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0), "snap should succeed");

    let snap = Snapshot::load(&out).unwrap();
    let paths: Vec<&str> = snap.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, vec!["real"]);
}
