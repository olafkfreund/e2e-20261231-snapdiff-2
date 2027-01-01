//! Directory tree scanning and hashing.
//!
//! [`scan`] walks a folder and returns a [`Snapshot`] of every regular file
//! in it (AC1). Symbolic links inside the folder are neither followed nor
//! listed, and sockets, named pipes and devices are skipped without being
//! opened (AC2). The root itself may be a symbolic link to a folder; it is
//! followed. Ignored entries are pruned before they are opened or listed
//! (AC9, AC11), and files named on the command line are left out however
//! their path is spelled (AC3), by comparing device and inode numbers.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use walkdir::WalkDir;

use crate::error::{Error, Result};
use crate::pattern::IgnoreSet;
use crate::snapshot::{FileEntry, Snapshot, hash_file};

/// Files that must never be counted as content of the scanned folder,
/// identified by `(device, inode)` so that any spelling of their path
/// (relative, absolute, through `..` or symbolic links) is recognised.
#[derive(Debug, Clone, Default)]
pub struct Exclusions {
    ids: HashSet<(u64, u64)>,
}

impl Exclusions {
    /// Builds the set from paths given on the command line. Symbolic links
    /// are followed; paths that do not exist (yet) are skipped, since they
    /// cannot be inside the folder.
    pub fn new<P: AsRef<Path>>(paths: &[P]) -> Self {
        let ids = paths
            .iter()
            .filter_map(|p| fs::metadata(p.as_ref()).ok())
            .map(|m| (m.dev(), m.ino()))
            .collect();
        Exclusions { ids }
    }

    /// Whether the file with this metadata is one of the excluded files.
    fn contains(&self, meta: &fs::Metadata) -> bool {
        !self.ids.is_empty() && self.ids.contains(&(meta.dev(), meta.ino()))
    }
}

/// Joins the normal components of `rel` with `/`, or `None` when a
/// component is not valid UTF-8.
fn rel_to_string(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        // walkdir only yields `root.join(name)...`, so nothing but normal
        // components appears after stripping the root.
        if let Component::Normal(name) = comp {
            parts.push(name.to_str()?);
        }
    }
    Some(parts.join("/"))
}

/// Scans the folder `root` and returns a snapshot of its regular files,
/// leaving out what `ignore` matches and the files in `exclude`.
///
/// Fails when `root` is missing or not a folder, when a folder cannot be
/// listed or a file cannot be read, and when a non-ignored name is not
/// valid UTF-8. Every error names the path involved.
pub fn scan(root: &Path, ignore: &IgnoreSet, exclude: &Exclusions) -> Result<Snapshot> {
    let meta = fs::metadata(root).map_err(|source| Error::Io {
        path: root.to_path_buf(),
        source,
    })?;
    if !meta.is_dir() {
        return Err(Error::NotADir(root.to_path_buf()));
    }

    let walker = WalkDir::new(root)
        .follow_links(false)
        .follow_root_links(true)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || ignore.is_empty() {
                return true;
            }
            // Match on the lossy form so a non-UTF-8 name can still be
            // ignored; names that are kept are checked strictly below.
            let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
            let rel = rel.to_string_lossy();
            !ignore.is_ignored(&rel)
        });

    let mut files = Vec::new();
    for item in walker {
        let entry = item.map_err(|e| {
            let path = e.path().unwrap_or(root).to_path_buf();
            let source = e
                .into_io_error()
                .unwrap_or_else(|| std::io::Error::other("cannot walk directory"));
            Error::Io { path, source }
        })?;
        if entry.depth() == 0 {
            continue;
        }

        let ft = entry.file_type();
        if ft.is_symlink() || !(ft.is_file() || ft.is_dir()) {
            // Links are not followed; sockets, pipes and devices are never
            // opened. Their names do not matter, so they cause no error.
            continue;
        }

        let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
        let rel = rel_to_string(rel).ok_or_else(|| Error::NonUtf8(entry.path().to_path_buf()))?;
        if ft.is_dir() {
            continue;
        }

        let meta = entry.metadata().map_err(|e| {
            let source = e
                .into_io_error()
                .unwrap_or_else(|| std::io::Error::other("cannot read metadata"));
            Error::Io {
                path: entry.path().to_path_buf(),
                source,
            }
        })?;
        if exclude.contains(&meta) {
            continue;
        }

        let (size, sha256) = hash_file(entry.path())?;
        files.push(FileEntry {
            path: rel,
            size,
            sha256,
        });
    }
    Ok(Snapshot::new(files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn write(root: &Path, rel: &str, content: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, content).unwrap();
        p
    }

    fn paths(snap: &Snapshot) -> Vec<&str> {
        snap.files.iter().map(|f| f.path.as_str()).collect()
    }

    fn scan_plain(root: &Path) -> Result<Snapshot> {
        scan(root, &IgnoreSet::default(), &Exclusions::default())
    }

    fn scan_ignoring(root: &Path, pats: &[&str]) -> Result<Snapshot> {
        scan(root, &IgnoreSet::new(pats).unwrap(), &Exclusions::default())
    }

    /// Permission bits do not stop root, so skip such tests when they would
    /// not prove anything.
    fn can_deny_access(p: &Path) -> bool {
        fs::read_dir(p).is_err() || fs::File::open(p).is_err()
    }

    #[test]
    fn lists_regular_files_at_any_depth_incl_hidden_and_empty() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "a.txt", "hello");
        write(root, ".hidden", "h");
        write(root, "empty", "");
        write(root, "sub/deep/x.bin", "x");
        write(root, ".git/config", "c");
        fs::create_dir_all(root.join("emptydir/inner")).unwrap();

        let snap = scan_plain(root).unwrap();
        assert_eq!(
            paths(&snap),
            [".git/config", ".hidden", "a.txt", "empty", "sub/deep/x.bin"]
        );
        let empty = snap.files.iter().find(|f| f.path == "empty").unwrap();
        assert_eq!((empty.size, empty.sha256.as_str()), (0, EMPTY_SHA));
        let a = snap.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert_eq!(a.size, 5);
        assert_eq!(
            a.sha256,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn empty_folder_gives_empty_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scan_plain(dir.path()).unwrap().files.is_empty());
    }

    #[test]
    fn output_sorted_by_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for p in ["a/b", "a.txt", "B"] {
            write(root, p, p);
        }
        assert_eq!(paths(&scan_plain(root).unwrap()), ["B", "a.txt", "a/b"]);
    }

    #[test]
    fn symlinks_inside_are_not_followed_or_listed() {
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

        assert_eq!(paths(&scan_plain(root).unwrap()), ["real"]);
    }

    #[test]
    fn symlinks_with_non_utf8_names_are_skipped_silently() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "f", "");
        symlink("f", root.join(OsStr::from_bytes(b"l\xff"))).unwrap();
        assert_eq!(paths(&scan_plain(root).unwrap()), ["f"]);
    }

    #[test]
    fn sockets_and_fifos_are_skipped_without_opening() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "f", "x");
        let _sock = std::os::unix::net::UnixListener::bind(root.join("sock")).unwrap();
        // A FIFO would block forever if opened for reading.
        let fifo_ok = std::process::Command::new("mkfifo")
            .arg(root.join("fifo"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        assert_eq!(paths(&scan_plain(root).unwrap()), ["f"]);
        if fifo_ok {
            assert!(root.join("fifo").exists());
        }
    }

    #[test]
    fn root_symlink_is_followed() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        write(&real, "sub/f", "x");
        let link = dir.path().join("link");
        symlink(&real, &link).unwrap();

        assert_eq!(paths(&scan_plain(&link).unwrap()), ["sub/f"]);
    }

    #[test]
    fn root_spelled_with_dot_and_trailing_slash() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "sub/f", "x");
        let spelled = PathBuf::from(format!("{}/./sub/../", dir.path().display()));
        assert_eq!(paths(&scan_plain(&spelled).unwrap()), ["sub/f"]);
    }

    #[test]
    fn missing_root_and_non_folder_root_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let err = scan_plain(&missing).unwrap_err();
        assert!(matches!(err, Error::Io { .. }));
        assert!(err.to_string().contains("missing"));

        let file = write(dir.path(), "file", "x");
        assert!(matches!(scan_plain(&file).unwrap_err(), Error::NotADir(_)));

        let link = dir.path().join("link_to_file");
        symlink(&file, &link).unwrap();
        assert!(matches!(scan_plain(&link).unwrap_err(), Error::NotADir(_)));
    }

    #[test]
    fn cli_named_files_are_excluded_under_any_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let snap_file = write(root, "sub/snap.json", "{}");
        write(root, "keep", "k");
        let other = tempfile::tempdir().unwrap();
        let alias = other.path().join("alias");
        symlink(&snap_file, &alias).unwrap();

        let spellings = [
            snap_file.clone(),
            root.join("sub/../sub/./snap.json"),
            root.join("sub").join("snap.json"),
            alias,
        ];
        for s in &spellings {
            let ex = Exclusions::new(std::slice::from_ref(s));
            let snap = scan(root, &IgnoreSet::default(), &ex).unwrap();
            assert_eq!(paths(&snap), ["keep"], "spelling {}", s.display());
        }

        // A path that does not exist yet excludes nothing.
        let ex = Exclusions::new(&[root.join("new.json")]);
        let snap = scan(root, &IgnoreSet::default(), &ex).unwrap();
        assert_eq!(paths(&snap), ["keep", "sub/snap.json"]);
    }

    #[test]
    fn excluded_file_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let f = write(root, "out.json", "x");
        fs::set_permissions(&f, fs::Permissions::from_mode(0o200)).unwrap();
        if !can_deny_access(&f) {
            return;
        }
        let ex = Exclusions::new(&[&f]);
        assert!(
            scan(root, &IgnoreSet::default(), &ex)
                .unwrap()
                .files
                .is_empty()
        );
    }

    #[test]
    fn ignore_by_name_and_by_path_prunes_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "a.log", "");
        write(root, "sub/b.log", "");
        write(root, "sub/keep.txt", "");
        write(root, "node_modules/x/y.js", "");
        write(root, "build/out/z", "");
        write(root, "other/build/out/z", "");
        write(root, "a.log.d/inner", "");

        let snap = scan_ignoring(root, &["*.log", "node_modules", "build/out"]).unwrap();
        assert_eq!(
            paths(&snap),
            ["a.log.d/inner", "other/build/out/z", "sub/keep.txt"]
        );

        let snap = scan_ignoring(root, &["sub"]).unwrap();
        assert!(paths(&snap).iter().all(|p| !p.starts_with("sub/")));
    }

    #[test]
    fn unreadable_file_is_an_error_naming_it_unless_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ok", "");
        let bad = write(root, "sub/secret.bin", "x");
        fs::set_permissions(&bad, fs::Permissions::from_mode(0o000)).unwrap();
        if !can_deny_access(&bad) {
            return;
        }

        let err = scan_plain(root).unwrap_err();
        assert!(err.to_string().contains("sub/secret.bin"), "{err}");

        assert_eq!(paths(&scan_ignoring(root, &["*.bin"]).unwrap()), ["ok"]);
        assert_eq!(paths(&scan_ignoring(root, &["sub"]).unwrap()), ["ok"]);
    }

    #[test]
    fn unlistable_folder_is_an_error_naming_it_unless_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ok", "");
        let locked = root.join("locked");
        write(root, "locked/f", "");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = can_deny_access(&locked);

        let result = scan_plain(root);
        let ignored = scan_ignoring(root, &["lock?d"]);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !denied {
            return;
        }

        let err = result.unwrap_err();
        assert!(err.to_string().contains("locked"), "{err}");
        assert_eq!(paths(&ignored.unwrap()), ["ok"]);
    }

    #[test]
    fn unlistable_root_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        write(&root, "f", "");
        fs::set_permissions(&root, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = can_deny_access(&root);
        let result = scan_plain(&root);
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        if !denied {
            return;
        }
        let err = result.unwrap_err();
        assert!(err.to_string().contains("root"), "{err}");
    }

    #[test]
    fn non_utf8_names_are_errors_unless_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "ok", "");
        let bad_file = root.join(OsStr::from_bytes(b"bad\xff.txt"));
        fs::write(&bad_file, "x").unwrap();

        let err = scan_plain(root).unwrap_err();
        assert!(matches!(err, Error::NonUtf8(_)), "{err}");
        assert_eq!(paths(&scan_ignoring(root, &["bad*.txt"]).unwrap()), ["ok"]);

        fs::remove_file(&bad_file).unwrap();
        let bad_dir = root.join(OsStr::from_bytes(b"d\xfe"));
        fs::create_dir(&bad_dir).unwrap();
        let err = scan_plain(root).unwrap_err();
        assert!(matches!(err, Error::NonUtf8(_)), "{err}");
        assert_eq!(paths(&scan_ignoring(root, &["d?"]).unwrap()), ["ok"]);
    }
}
