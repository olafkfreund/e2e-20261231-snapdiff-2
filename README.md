# snapdiff

`snapdiff` records a snapshot of a folder (every regular file with its size
and SHA-256) in a JSON file, and later tells you which files were added,
removed, changed or moved. Linux only.

## Build

Requires Rust 1.85 or newer.

```sh
cargo build --release
```

The binary is `target/release/snapdiff`.

## Test

```sh
cargo test
```

## Commands

### `snapdiff snap <DIR> -o <FILE> [--ignore <PATTERN>]...`

Writes the snapshot of `DIR` to `FILE`, replacing an existing file. Prints
nothing on success. If it fails, `FILE` is not created and an existing `FILE`
keeps its content.

Every regular file at any depth is listed, hidden and empty files too.
Folders are not entries. Symbolic links inside the folder are neither
followed nor listed; sockets, pipes and devices are skipped. The files named
on the command line are never counted as content of the folder.

### `snapdiff diff <OLD> <NEW> [--json] [--ignore <PATTERN>]...`

Compares the snapshot file `OLD` with `NEW`, a folder or another snapshot
file. Only paths and content are compared, not times, owners or permissions.

- `added`: path only in `NEW`.
- `removed`: path only in `OLD`.
- `changed`: path in both with a different SHA-256.
- `moved`: a path only in `OLD` and a path only in `NEW` with the same
  content. With several candidates, the sorted old paths are paired with the
  sorted new paths, first with first. Empty files are never paired.

Text output has one line per difference, in this order, each group sorted
by path (UTF-8 bytes):

```
added: PATH
removed: PATH
changed: PATH
moved: OLDPATH -> NEWPATH
```

With no differences nothing is printed. With `--json` one object is printed
with all four fields always present:

```json
{"added":[],"removed":[],"changed":["a.txt"],"moved":[{"from":"x","to":"y"}]}
```

### Example

```sh
snapdiff snap project -o before.json --ignore target --ignore '*.log'
# ... work on the project ...
snapdiff diff before.json project --ignore target --ignore '*.log'
```

## Ignore patterns

`--ignore` may be given several times.

- `*` matches any number of characters except `/`.
- `?` matches exactly one character except `/`.
- Every other character, including `[`, `{`, `!` and `\`, matches itself.
- Matching is case-sensitive, covers the whole text, and `*` and `?` also
  match a leading dot.
- A pattern without `/` is matched against the name of every file and folder
  at any depth (`*.log`).
- A pattern with `/` is matched against the path relative to the compared
  folder, from its start (`src/*.tmp`).
- A match on a folder leaves out everything in it.
- An empty pattern, or one starting or ending with `/`, is an error.

In `diff`, patterns apply to both sides, including the entries of snapshot
files. A snapshot does not remember the patterns it was made with.

## Snapshot format

```json
{"version": 1, "files": [{"path": "a/b.txt", "size": 3, "sha256": "…"}]}
```

`path` is relative, `/`-separated; `files` is sorted by path.

## Exit codes

| Code | Meaning                                                   |
|------|-----------------------------------------------------------|
| 0    | Success; for `diff`, no differences                       |
| 1    | `diff` found differences                                  |
| 2    | Any error (nothing on standard output, message on stderr) |

Errors include wrong arguments, unreadable files or folders, a `DIR` that is
not a folder, an `OLD` that is not a valid version 1 snapshot, a missing
`NEW`, invalid patterns, names that are not valid UTF-8, and a `FILE` that
cannot be written.
