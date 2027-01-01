//! The `snapdiff` command-line interface.
//!
//! - `snapdiff snap <DIR> -o <FILE> [--ignore <PATTERN>]...` writes the
//!   snapshot of `DIR` to `FILE` (AC1, AC13).
//! - `snapdiff diff <OLD> <NEW> [--json] [--ignore <PATTERN>]...` compares
//!   the snapshot file `OLD` with `NEW`, a folder or another snapshot file
//!   (AC4-AC8, AC10).
//!
//! Exit codes (AC8, AC12): 0 = success / no differences, 1 = differences,
//! 2 = any error, including wrong arguments. On error nothing is written to
//! standard output and a message goes to standard error.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use snapdiff::diff::{Diff, compare};
use snapdiff::error::{Error, Result};
use snapdiff::pattern::IgnoreSet;
use snapdiff::scan::{Exclusions, scan};
use snapdiff::snapshot::Snapshot;

/// Exit code when there are no differences, or `snap` succeeded.
const EXIT_OK: u8 = 0;
/// Exit code when `diff` found differences.
const EXIT_DIFF: u8 = 1;
/// Exit code for every error.
const EXIT_ERROR: u8 = 2;

/// Record a snapshot of a folder and later see what changed.
#[derive(Debug, Parser)]
#[command(name = "snapdiff", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Write the snapshot of DIR to FILE, replacing an existing file.
    Snap {
        /// Folder to snapshot.
        #[arg(value_name = "DIR")]
        dir: PathBuf,
        /// Snapshot file to write.
        #[arg(short = 'o', long = "output", value_name = "FILE", required = true)]
        output: PathBuf,
        /// Leave out files and folders matching PATTERN (repeatable).
        #[arg(long = "ignore", value_name = "PATTERN")]
        ignore: Vec<String>,
    },
    /// Compare the snapshot file OLD with NEW (a folder or a snapshot file).
    Diff {
        /// Snapshot file to compare from.
        #[arg(value_name = "OLD")]
        old: PathBuf,
        /// Folder or snapshot file to compare to.
        #[arg(value_name = "NEW")]
        new: PathBuf,
        /// Print the differences as one JSON object.
        #[arg(long)]
        json: bool,
        /// Leave out files and folders matching PATTERN on both sides
        /// (repeatable).
        #[arg(long = "ignore", value_name = "PATTERN")]
        ignore: Vec<String>,
    },
}

fn main() -> ExitCode {
    ExitCode::from(run_main(std::env::args_os()))
}

/// Parses `args` (program name first), runs the command and returns the
/// exit code. Output goes to the real standard output and error.
fn run_main<I, T>(args: I) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            // `--help` and `--version` are not errors; clap reports them
            // through the same path but wants standard output.
            let code = if e.use_stderr() { EXIT_ERROR } else { EXIT_OK };
            let _ = e.print();
            return code;
        }
    };

    let mut out = Vec::new();
    match run(cli.command, &mut out) {
        Ok(code) => {
            let mut stdout = std::io::stdout().lock();
            match stdout.write_all(&out).and_then(|()| stdout.flush()) {
                Ok(()) => code,
                Err(e) => {
                    eprintln!("snapdiff: cannot write to standard output: {e}");
                    EXIT_ERROR
                }
            }
        }
        Err(e) => {
            eprintln!("snapdiff: {e}");
            EXIT_ERROR
        }
    }
}

/// Runs one command, appending what belongs on standard output to `out`.
/// `out` is only printed when the command succeeds, so an error never
/// leaves partial output behind.
fn run(command: Command, out: &mut Vec<u8>) -> Result<u8> {
    match command {
        Command::Snap {
            dir,
            output,
            ignore,
        } => {
            snap(&dir, &output, &ignore)?;
            Ok(EXIT_OK)
        }
        Command::Diff {
            old,
            new,
            json,
            ignore,
        } => {
            let diff = diff(&old, &new, &ignore)?;
            let text = if json {
                diff.render_json()
            } else {
                diff.render_text()
            };
            out.extend_from_slice(text.as_bytes());
            Ok(if diff.is_empty() { EXIT_OK } else { EXIT_DIFF })
        }
    }
}

/// `snap`: scans `dir` and writes the snapshot to `output`. Nothing is
/// written unless the whole scan succeeds, and the write itself is atomic.
fn snap(dir: &Path, output: &Path, ignore: &[String]) -> Result<()> {
    let ignore = IgnoreSet::new(ignore)?;
    let exclude = Exclusions::new(&[output]);
    let snapshot = scan(dir, &ignore, &exclude)?;
    snapshot.save(output)
}

/// `diff`: loads `old`, loads or scans `new`, applies `ignore` to both
/// sides and compares them.
fn diff(old: &Path, new: &Path, ignore: &[String]) -> Result<Diff> {
    let ignore = IgnoreSet::new(ignore)?;
    let old_snap = load_snapshot(old)?;

    let new_meta = fs::metadata(new).map_err(|source| Error::Io {
        path: new.to_path_buf(),
        source,
    })?;
    let new_snap = if new_meta.is_dir() {
        scan(new, &ignore, &Exclusions::new(&[old, new]))?
    } else {
        load_snapshot(new)?
    };

    // Patterns apply to the entries of snapshot files too; a match on a
    // folder leaves out everything below it. For a scanned folder this is
    // a no-op, since `scan` already pruned what is ignored.
    let entries = |snap: &Snapshot| -> Vec<(String, u64, String)> {
        snap.files
            .iter()
            .filter(|f| !ignore.is_ignored_with_ancestors(&f.path))
            .map(|f| (f.path.clone(), f.size, f.sha256.clone()))
            .collect()
    };
    let old_entries = entries(&old_snap);
    let new_entries = entries(&new_snap);
    Ok(compare(
        old_entries
            .iter()
            .map(|(p, s, h)| (p.as_str(), *s, h.as_str())),
        new_entries
            .iter()
            .map(|(p, s, h)| (p.as_str(), *s, h.as_str())),
    ))
}

/// Loads a snapshot file, with a clear message when `path` is a folder.
fn load_snapshot(path: &Path) -> Result<Snapshot> {
    if path.is_dir() {
        return Err(Error::Snapshot {
            path: path.to_path_buf(),
            msg: "not a snapshot file: is a directory".to_string(),
        });
    }
    Snapshot::load(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn parse(args: &[&str]) -> std::result::Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("snapdiff").chain(args.iter().copied()))
    }

    /// Runs a command line, returning the exit code and captured stdout.
    fn exec(args: &[&str]) -> (u8, String) {
        let cli = match parse(args) {
            Ok(cli) => cli,
            Err(e) => {
                return (
                    if e.use_stderr() { EXIT_ERROR } else { EXIT_OK },
                    String::new(),
                );
            }
        };
        let mut out = Vec::new();
        match run(cli.command, &mut out) {
            Ok(code) => (code, String::from_utf8(out).unwrap()),
            Err(_) => (EXIT_ERROR, String::new()),
        }
    }

    fn s(p: &Path) -> &str {
        p.to_str().unwrap()
    }

    #[test]
    fn snap_then_diff_is_clean_then_reports_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        write(&dir, "a.txt", "a");
        write(&dir, "b.txt", "b");
        write(&dir, "sub/c.txt", "c");
        let snap = tmp.path().join("s.json");

        assert_eq!(exec(&["snap", s(&dir), "-o", s(&snap)]), (0, String::new()));
        assert!(Snapshot::load(&snap).is_ok());
        assert_eq!(exec(&["diff", s(&snap), s(&dir)]), (0, String::new()));

        write(&dir, "new.txt", "n");
        fs::remove_file(dir.join("b.txt")).unwrap();
        write(&dir, "a.txt", "A");
        fs::rename(dir.join("sub/c.txt"), dir.join("sub/moved.txt")).unwrap();

        let (code, out) = exec(&["diff", s(&snap), s(&dir)]);
        assert_eq!(code, 1);
        assert_eq!(
            out,
            "added: new.txt\nremoved: b.txt\nchanged: a.txt\nmoved: sub/c.txt -> sub/moved.txt\n"
        );

        let (code, out) = exec(&["diff", "--json", s(&snap), s(&dir)]);
        assert_eq!(code, 1);
        assert_eq!(
            out,
            "{\"added\":[\"new.txt\"],\"removed\":[\"b.txt\"],\"changed\":[\"a.txt\"],\
             \"moved\":[{\"from\":\"sub/c.txt\",\"to\":\"sub/moved.txt\"}]}\n"
        );
    }

    #[test]
    fn diff_against_folder_equals_diff_against_its_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        write(&dir, "a", "1");
        write(&dir, "b", "2");
        let old = tmp.path().join("old.json");
        exec(&["snap", s(&dir), "-o", s(&old)]);
        write(&dir, "a", "changed");
        write(&dir, "c", "3");
        let new = tmp.path().join("new.json");
        exec(&["snap", s(&dir), "-o", s(&new)]);

        let folder = exec(&["diff", s(&old), s(&dir)]);
        let file = exec(&["diff", s(&old), s(&new)]);
        assert_eq!(folder, file);
        assert_eq!(folder.0, 1);
    }

    #[test]
    fn snapshot_inside_folder_is_not_content() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        write(dir, "a", "1");
        let snap = dir.join("snap.json");
        assert_eq!(exec(&["snap", s(dir), "-o", s(&snap)]).0, 0);
        assert_eq!(Snapshot::load(&snap).unwrap().files.len(), 1);
        // Snapping again over the existing file keeps it out as well.
        assert_eq!(exec(&["snap", s(dir), "-o", s(&snap)]).0, 0);
        assert_eq!(Snapshot::load(&snap).unwrap().files.len(), 1);
        assert_eq!(exec(&["diff", s(&snap), s(dir)]), (0, String::new()));
    }

    #[test]
    fn ignore_applies_to_both_sides_incl_snapshot_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        write(&dir, "keep.txt", "k");
        write(&dir, "x.log", "l");
        write(&dir, "build/out.bin", "o");
        let snap = tmp.path().join("s.json");
        exec(&["snap", s(&dir), "-o", s(&snap)]);
        write(&dir, "x.log", "changed");
        write(&dir, "build/out.bin", "changed");
        write(&dir, "build/more", "m");
        fs::remove_file(dir.join("keep.txt")).unwrap();

        let (code, out) = exec(&[
            "diff",
            s(&snap),
            s(&dir),
            "--ignore",
            "*.log",
            "--ignore",
            "build",
        ]);
        assert_eq!((code, out.as_str()), (1, "removed: keep.txt\n"));

        let new = tmp.path().join("n.json");
        exec(&["snap", s(&dir), "-o", s(&new)]);
        let (code, out) = exec(&[
            "diff",
            s(&snap),
            s(&new),
            "--ignore",
            "*.log",
            "--ignore",
            "build",
        ]);
        assert_eq!((code, out.as_str()), (1, "removed: keep.txt\n"));
    }

    #[test]
    fn errors_exit_2_without_output() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        write(&dir, "a", "1");
        let snap = tmp.path().join("s.json");
        exec(&["snap", s(&dir), "-o", s(&snap)]);
        let bad_json = tmp.path().join("bad.json");
        fs::write(&bad_json, "not json").unwrap();
        let v2 = tmp.path().join("v2.json");
        fs::write(&v2, r#"{"version": 2, "files": []}"#).unwrap();
        let missing = tmp.path().join("missing");
        let file = dir.join("a");

        let cases: Vec<Vec<&str>> = vec![
            vec![],
            vec!["bogus"],
            vec!["snap"],
            vec!["snap", s(&dir)],
            vec!["snap", "-o", s(&snap)],
            vec!["diff", s(&snap)],
            vec!["diff", s(&snap), s(&dir), "--nope"],
            vec!["snap", s(&file), "-o", s(&snap)],
            vec!["snap", s(&missing), "-o", s(&snap)],
            vec!["diff", s(&dir), s(&dir)],
            vec!["diff", s(&bad_json), s(&dir)],
            vec!["diff", s(&v2), s(&dir)],
            vec!["diff", s(&snap), s(&bad_json)],
            vec!["diff", s(&snap), s(&missing)],
            vec!["diff", s(&missing), s(&dir)],
            vec!["diff", s(&snap), s(&dir), "--ignore", ""],
            vec!["diff", s(&snap), s(&dir), "--ignore", "/a"],
            vec!["snap", s(&dir), "-o", s(&snap), "--ignore", "a/"],
        ];
        for args in cases {
            assert_eq!(exec(&args), (EXIT_ERROR, String::new()), "args: {args:?}");
        }
    }

    #[test]
    fn help_and_version_are_not_errors() {
        assert_eq!(exec(&["--help"]).0, EXIT_OK);
        assert_eq!(exec(&["--version"]).0, EXIT_OK);
    }

    #[test]
    fn failed_snap_creates_nothing_and_keeps_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("s.json");
        let missing = tmp.path().join("missing");

        assert_eq!(exec(&["snap", s(&missing), "-o", s(&out)]).0, EXIT_ERROR);
        assert!(!out.exists());

        fs::write(&out, "old content").unwrap();
        assert_eq!(exec(&["snap", s(&missing), "-o", s(&out)]).0, EXIT_ERROR);
        assert_eq!(fs::read_to_string(&out).unwrap(), "old content");

        // A bad pattern fails before anything is written.
        let dir = tmp.path().join("d");
        write(&dir, "a", "1");
        assert_eq!(
            exec(&["snap", s(&dir), "-o", s(&out), "--ignore", ""]).0,
            EXIT_ERROR
        );
        assert_eq!(fs::read_to_string(&out).unwrap(), "old content");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    #[test]
    fn unwritable_output_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("d");
        write(&dir, "a", "1");
        let out = tmp.path().join("no/such/dir/s.json");
        assert_eq!(exec(&["snap", s(&dir), "-o", s(&out)]).0, EXIT_ERROR);
        assert!(!out.exists());
        // A folder cannot be replaced by the snapshot file.
        assert_eq!(exec(&["snap", s(&dir), "-o", s(&dir)]).0, EXIT_ERROR);
        assert!(dir.join("a").exists());
    }

    #[test]
    fn run_main_exit_codes() {
        assert_eq!(run_main(["snapdiff"]), EXIT_ERROR);
    }
}
