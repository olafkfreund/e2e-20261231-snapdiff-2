//! Snapshot data model and (de)serialization.
//!
//! A snapshot file is exactly
//! `{"version": 1, "files": [{"path": str, "size": int, "sha256": str}]}`.
//! Unknown fields, missing fields, wrong types and any other `version` are
//! rejected when loading.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// The only snapshot format version snapdiff reads and writes.
pub const VERSION: u64 = 1;

/// One regular file in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    /// Path relative to the snapshotted folder, `/`-separated, no `./` prefix.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// SHA-256 of the content as 64 lowercase hexadecimal characters.
    pub sha256: String,
}

/// A whole snapshot: the format version and the files sorted by path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub version: u64,
    pub files: Vec<FileEntry>,
}

impl Snapshot {
    /// Builds a snapshot of the current version, sorting `files` by the
    /// UTF-8 bytes of their path.
    pub fn new(mut files: Vec<FileEntry>) -> Self {
        sort_entries(&mut files);
        Snapshot {
            version: VERSION,
            files,
        }
    }

    /// Serializes the snapshot as pretty-printed JSON ending in a newline.
    pub fn to_json(&self) -> String {
        // Serializing plain strings and integers cannot fail.
        let mut out = serde_json::to_string_pretty(self).expect("snapshot serializes to JSON");
        out.push('\n');
        out
    }

    /// Parses and validates snapshot JSON; `path` is only used in messages.
    pub fn from_json(text: &str, path: &Path) -> Result<Self> {
        let bad = |msg: String| Error::Snapshot {
            path: path.to_path_buf(),
            msg,
        };

        // Check the version first so a future format gets a clear message
        // instead of a complaint about some unknown field.
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| bad(format!("not valid JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| bad("not a snapshot: expected a JSON object".to_string()))?;
        match obj.get("version") {
            None => return Err(bad("not a snapshot: missing field `version`".to_string())),
            Some(v) if v.as_u64() == Some(VERSION) => {}
            Some(v) => return Err(bad(format!("unsupported snapshot version {v}"))),
        }

        let mut snap: Snapshot =
            serde_json::from_value(value).map_err(|e| bad(format!("not a valid snapshot: {e}")))?;

        let mut seen = HashSet::with_capacity(snap.files.len());
        for entry in &snap.files {
            if !is_valid_rel_path(&entry.path) {
                return Err(bad(format!("invalid path '{}'", entry.path)));
            }
            if !is_valid_sha256(&entry.sha256) {
                return Err(bad(format!(
                    "invalid sha256 '{}' for '{}'",
                    entry.sha256, entry.path
                )));
            }
            if !seen.insert(entry.path.as_str()) {
                return Err(bad(format!("duplicate path '{}'", entry.path)));
            }
        }
        sort_entries(&mut snap.files);
        Ok(snap)
    }

    /// Reads and validates the snapshot file at `path`.
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidData {
                Error::Snapshot {
                    path: path.to_path_buf(),
                    msg: "not valid JSON: file is not valid UTF-8".to_string(),
                }
            } else {
                Error::Io {
                    path: path.to_path_buf(),
                    source: e,
                }
            }
        })?;
        Self::from_json(&text, path)
    }

    /// Writes the snapshot to `path` atomically (see [`write_atomic`]).
    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, self.to_json().as_bytes())
    }
}

/// Sorts entries by the UTF-8 bytes of their path (`B` < `a`, `a.txt` < `a/b`).
pub fn sort_entries(files: &mut [FileEntry]) {
    // `str`'s `Ord` is lexicographic over the UTF-8 bytes.
    files.sort_by(|a, b| a.path.cmp(&b.path));
}

/// Returns the size and lowercase hex SHA-256 of the file at `path`.
pub fn hash_file(path: &Path) -> Result<(u64, String)> {
    let io_err = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size: u64 = 0;
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_err(e)),
        };
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, to_hex(&hasher.finalize())))
}

/// Writes `contents` to `dest` so that `dest` either gets the full new
/// content or is left exactly as it was: the data goes to a temporary file
/// next to `dest`, which is then renamed over it. On failure the temporary
/// file is removed and nothing new is left behind.
pub fn write_atomic(dest: &Path, contents: &[u8]) -> Result<()> {
    let io_err = |source| Error::Io {
        path: dest.to_path_buf(),
        source,
    };
    let file_name = dest.file_name().ok_or_else(|| {
        io_err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a file name",
        ))
    })?;
    let dir = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };

    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(file_name);
    tmp_name.push(format!(".snapdiff-tmp-{}", std::process::id()));
    let tmp = dir.join(tmp_name);

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(io_err)?;

    let result = file
        .write_all(contents)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            fs::rename(&tmp, dest)
        });
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(io_err(e));
    }
    Ok(())
}

/// Lowercase hexadecimal encoding.
fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    s
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A relative `/`-separated path without empty, `.` or `..` parts.
fn is_valid_rel_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains('\0')
        && p.split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn entry(path: &str, size: u64, sha: &str) -> FileEntry {
        FileEntry {
            path: path.to_string(),
            size,
            sha256: sha.to_string(),
        }
    }

    fn load_str(text: &str) -> Result<Snapshot> {
        Snapshot::from_json(text, Path::new("snap.json"))
    }

    fn assert_rejected(text: &str) {
        let err = load_str(text).expect_err(text);
        assert!(matches!(err, Error::Snapshot { .. }), "{err:?}");
        assert!(err.to_string().starts_with("snap.json: "), "{err}");
    }

    #[test]
    fn serializes_exact_fields() {
        let snap = Snapshot::new(vec![entry("a", 0, EMPTY_SHA)]);
        let v: serde_json::Value = serde_json::from_str(&snap.to_json()).unwrap();
        let obj = v.as_object().unwrap();
        let mut keys: Vec<_> = obj.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["files", "version"]);
        assert_eq!(obj["version"], 1);
        let file = obj["files"][0].as_object().unwrap();
        let mut keys: Vec<_> = file.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["path", "sha256", "size"]);
        assert_eq!(file["path"], "a");
        assert_eq!(file["size"], 0);
        assert_eq!(file["sha256"], EMPTY_SHA);
    }

    #[test]
    fn new_sorts_by_bytes() {
        let snap = Snapshot::new(vec![
            entry("a/b", 0, EMPTY_SHA),
            entry("a", 0, EMPTY_SHA),
            entry("a.txt", 0, EMPTY_SHA),
            entry("B", 0, EMPTY_SHA),
        ]);
        let paths: Vec<_> = snap.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["B", "a", "a.txt", "a/b"]);
    }

    #[test]
    fn round_trip() {
        let snap = Snapshot::new(vec![
            entry("x/y.txt", 3, &"a".repeat(64)),
            entry("b", 0, EMPTY_SHA),
        ]);
        let back = load_str(&snap.to_json()).unwrap();
        assert_eq!(back, snap);
    }

    #[test]
    fn load_sorts_unsorted_input() {
        let text = format!(
            r#"{{"version":1,"files":[{{"path":"b","size":0,"sha256":"{EMPTY_SHA}"}},{{"path":"a","size":0,"sha256":"{EMPTY_SHA}"}}]}}"#
        );
        let snap = load_str(&text).unwrap();
        assert_eq!(snap.files[0].path, "a");
    }

    #[test]
    fn rejects_malformed() {
        let ok_file = format!(r#"{{"path":"a","size":1,"sha256":"{EMPTY_SHA}"}}"#);
        assert_rejected("");
        assert_rejected("not json");
        assert_rejected("[]");
        assert_rejected(r#"{"files":[]}"#);
        assert_rejected(r#"{"version":2,"files":[]}"#);
        assert_rejected(r#"{"version":"1","files":[]}"#);
        assert_rejected(r#"{"version":1.5,"files":[]}"#);
        assert_rejected(r#"{"version":1}"#);
        assert_rejected(r#"{"version":1,"files":{}}"#);
        assert_rejected(r#"{"version":1,"files":[],"extra":0}"#);
        assert_rejected(&format!(r#"{{"version":1,"files":[{ok_file},{ok_file}]}}"#));
        let bad_files = [
            format!(r#"{{"path":"a","size":"1","sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":"a","size":-1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":1,"size":1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"size":1,"sha256":"{EMPTY_SHA}"}}"#),
            r#"{"path":"a","sha256":"x"}"#.to_string(),
            r#"{"path":"a","size":1}"#.to_string(),
            format!(r#"{{"path":"a","size":1,"sha256":"{EMPTY_SHA}","mtime":0}}"#),
            r#"{"path":"a","size":1,"sha256":"abc"}"#.to_string(),
            format!(
                r#"{{"path":"a","size":1,"sha256":"{}"}}"#,
                EMPTY_SHA.to_uppercase()
            ),
            format!(r#"{{"path":"","size":1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":"/a","size":1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":"./a","size":1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":"a/","size":1,"sha256":"{EMPTY_SHA}"}}"#),
            format!(r#"{{"path":"a/../b","size":1,"sha256":"{EMPTY_SHA}"}}"#),
        ];
        for f in bad_files {
            assert_rejected(&format!(r#"{{"version":1,"files":[{f}]}}"#));
        }
    }

    #[test]
    fn load_reads_file_and_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.json");
        let snap = Snapshot::new(vec![entry("a", 0, EMPTY_SHA)]);
        snap.save(&good).unwrap();
        assert_eq!(Snapshot::load(&good).unwrap(), snap);

        let bad = dir.path().join("bad.json");
        fs::write(&bad, "{").unwrap();
        let err = Snapshot::load(&bad).unwrap_err();
        assert!(err.to_string().contains("bad.json"), "{err}");

        let binary = dir.path().join("bin.json");
        fs::write(&binary, [0xff, 0xfe]).unwrap();
        assert!(matches!(
            Snapshot::load(&binary),
            Err(Error::Snapshot { .. })
        ));

        let missing = dir.path().join("missing.json");
        let err = Snapshot::load(&missing).unwrap_err();
        assert!(matches!(err, Error::Io { .. }));
        assert!(err.to_string().contains("missing.json"), "{err}");

        let err = Snapshot::load(dir.path()).unwrap_err();
        assert!(err.to_string().contains(&*dir.path().to_string_lossy()));
    }

    #[test]
    fn hash_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("empty");
        fs::write(&p, b"").unwrap();
        assert_eq!(hash_file(&p).unwrap(), (0, EMPTY_SHA.to_string()));
    }

    #[test]
    fn hash_known_content() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("abc");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(
            hash_file(&p).unwrap(),
            (
                3,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string()
            )
        );
        let big = dir.path().join("big");
        fs::write(&big, vec![7u8; 200_000]).unwrap();
        assert_eq!(hash_file(&big).unwrap().0, 200_000);
    }

    #[test]
    fn hash_missing_file_names_path() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("nope");
        let err = hash_file(&p).unwrap_err();
        assert!(err.to_string().contains("nope"), "{err}");
    }

    #[test]
    fn write_atomic_replaces_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("out.json");
        fs::write(&p, "old").unwrap();
        write_atomic(&p, b"new").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "new");
        let names: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(names.len(), 1, "temporary file left behind");
    }

    #[test]
    fn write_atomic_missing_parent_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("no/such/out.json");
        let err = write_atomic(&p, b"x").unwrap_err();
        assert!(err.to_string().contains("out.json"), "{err}");
        assert!(!dir.path().join("no").exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn write_atomic_failure_keeps_existing_dest() {
        // Renaming a file over a non-empty directory fails; the directory
        // and its content must stay and no temporary file may remain.
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dest");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("keep"), "content").unwrap();
        assert!(write_atomic(&dest, b"x").is_err());
        assert_eq!(fs::read_to_string(dest.join("keep")).unwrap(), "content");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
