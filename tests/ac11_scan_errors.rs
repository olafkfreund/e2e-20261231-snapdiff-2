// AC#11: A file that cannot be read or a folder that cannot be listed is an
// error naming the path; a non-UTF-8 name is an error; ignored entries are
// never opened, so they cause no error.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use snapdiff::pattern::IgnoreSet;
use snapdiff::scan::{Exclusions, scan};

fn write(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, content).unwrap();
}

fn paths(snap: &snapdiff::snapshot::Snapshot) -> Vec<&str> {
    snap.files.iter().map(|f| f.path.as_str()).collect()
}

fn run(root: &Path, pats: &[&str]) -> snapdiff::error::Result<snapdiff::snapshot::Snapshot> {
    scan(root, &IgnoreSet::new(pats).unwrap(), &Exclusions::default())
}

#[test]
fn unreadable_file_is_error_naming_path_unless_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "ok", "");
    write(root, "sub/secret.bin", "x");
    let bad = root.join("sub/secret.bin");
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&bad).is_ok() {
        return; // running as root: permissions do not deny access
    }

    let err = run(root, &[]).unwrap_err();
    assert!(err.to_string().contains("sub/secret.bin"), "{err}");
    assert_eq!(paths(&run(root, &["*.bin"]).unwrap()), ["ok"]);
    assert_eq!(paths(&run(root, &["sub"]).unwrap()), ["ok"]);
}

#[test]
fn unlistable_folder_is_error_naming_path_unless_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "ok", "");
    write(root, "locked/f", "");
    let locked = root.join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read_dir(&locked).is_err();

    let plain = run(root, &[]);
    let ignored = run(root, &["locked"]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if !denied {
        return;
    }

    let err = plain.unwrap_err();
    assert!(err.to_string().contains("locked"), "{err}");
    assert_eq!(paths(&ignored.unwrap()), ["ok"]);
}

#[test]
fn non_utf8_names_are_errors_unless_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "ok", "");
    let bad_file = root.join(OsStr::from_bytes(b"bad\xff.txt"));
    fs::write(&bad_file, "x").unwrap();

    assert!(run(root, &[]).is_err(), "non-UTF-8 file name must be an error");
    assert_eq!(paths(&run(root, &["bad*.txt"]).unwrap()), ["ok"]);

    fs::remove_file(&bad_file).unwrap();
    fs::create_dir(root.join(OsStr::from_bytes(b"d\xfe"))).unwrap();
    assert!(run(root, &[]).is_err(), "non-UTF-8 folder name must be an error");
    assert_eq!(paths(&run(root, &["d?"]).unwrap()), ["ok"]);
}
