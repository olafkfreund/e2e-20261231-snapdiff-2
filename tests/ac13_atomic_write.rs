// AC#13: When snap fails, FILE is not created, and an existing FILE keeps
// its content. Target: snapdiff::snapshot::write_atomic.

use std::fs;

use snapdiff::snapshot::write_atomic;

#[test]
fn failed_write_does_not_create_file_when_parent_is_missing() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("no_such_dir").join("snap.json");

    let result = write_atomic(&dest, b"new content");

    assert!(result.is_err(), "writing into a missing directory must fail");
    assert!(!dest.exists(), "FILE must not be created on failure");
    assert!(
        !dir.path().join("no_such_dir").exists(),
        "no directory may be created on failure"
    );
    Ok(())
}

#[test]
fn failed_write_keeps_existing_file_content() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("snap.json");
    fs::write(&dest, b"old content")?;

    // Occupy the temporary file name so the atomic write cannot start.
    let tmp = dir
        .path()
        .join(format!(".snap.json.snapdiff-tmp-{}", std::process::id()));
    fs::write(&tmp, b"blocker")?;

    let result = write_atomic(&dest, b"new content");

    assert!(result.is_err(), "write must fail when temp file is taken");
    assert_eq!(
        fs::read(&dest)?,
        b"old content".to_vec(),
        "existing FILE must keep its content"
    );
    Ok(())
}

#[test]
fn failed_rename_over_directory_keeps_dest_and_leaves_no_temp_file() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("snap.json");
    fs::create_dir(&dest)?;
    fs::write(dest.join("inner.txt"), b"inner")?;

    let result = write_atomic(&dest, b"new content");

    assert!(result.is_err(), "renaming a file over a directory must fail");
    assert!(dest.is_dir(), "dest must be left as it was");
    assert_eq!(fs::read(dest.join("inner.txt"))?, b"inner".to_vec());
    let leftovers: Vec<_> = fs::read_dir(dir.path())?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "temp file must be removed: {leftovers:?}");
    Ok(())
}

#[test]
fn successful_write_creates_file_with_content() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("snap.json");

    write_atomic(&dest, b"hello")?;

    assert_eq!(fs::read(&dest)?, b"hello".to_vec());
    Ok(())
}
