// Criterion (AC#5): A moved file is a path only in OLD and a path only in NEW
// with the same SHA-256; empty files are never paired. Candidates are paired
// first-with-first in sorted path order; a copy is reported as added; a swap
// of two files' contents is reported as two changed files.

use snapdiff::diff::compare;

const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

type Entry<'a> = (&'a str, u64, &'a str);

fn snap<'a>(entries: &[(&'a str, &'a str)]) -> Vec<Entry<'a>> {
    entries
        .iter()
        .map(|&(p, h)| (p, if h == EMPTY_SHA256 { 0 } else { 5 }, h))
        .collect()
}

#[test]
fn file_only_in_old_and_only_in_new_with_same_hash_is_a_move() {
    let old = snap(&[("a.txt", H1)]);
    let new = snap(&[("b.txt", H1)]);
    let d = compare(old, new);
    assert_eq!(d.moved.len(), 1, "expected exactly one move");
    assert_eq!(d.moved[0].from, "a.txt");
    assert_eq!(d.moved[0].to, "b.txt");
    assert!(d.added.is_empty(), "moved file must not be added");
    assert!(d.removed.is_empty(), "moved file must not be removed");
}

#[test]
fn moves_pair_first_with_first_in_sorted_order() {
    let old = snap(&[("a1.txt", H1), ("a2.txt", H1)]);
    let new = snap(&[("b1.txt", H1), ("b2.txt", H1)]);
    let d = compare(old, new);
    assert_eq!(d.moved.len(), 2, "expected two moves");
    assert_eq!(d.moved[0].from, "a1.txt");
    assert_eq!(d.moved[0].to, "b1.txt");
    assert_eq!(d.moved[1].from, "a2.txt");
    assert_eq!(d.moved[1].to, "b2.txt");
}

#[test]
fn empty_files_are_never_paired_as_moves() {
    let old = snap(&[("a.txt", EMPTY_SHA256)]);
    let new = snap(&[("b.txt", EMPTY_SHA256)]);
    let d = compare(old, new);
    assert!(d.moved.is_empty(), "empty files must not be paired");
    assert_eq!(d.removed.len(), 1, "old empty file is removed");
    assert_eq!(d.added.len(), 1, "new empty file is added");
}

#[test]
fn copy_is_reported_as_added_not_moved() {
    let old = snap(&[("a.txt", H1)]);
    let new = snap(&[("a.txt", H1), ("b.txt", H1)]);
    let d = compare(old, new);
    assert!(d.moved.is_empty(), "a copy is not a move");
    assert_eq!(d.added.len(), 1, "copy is added");
    assert!(d.removed.is_empty());
}

#[test]
fn swapped_contents_are_two_changed_files() {
    let old = snap(&[("a.txt", H1), ("b.txt", H2)]);
    let new = snap(&[("a.txt", H2), ("b.txt", H1)]);
    let d = compare(old, new);
    assert_eq!(d.changed.len(), 2, "swap is two changed files");
    assert!(d.moved.is_empty(), "swap is not a move");
    assert!(d.added.is_empty());
    assert!(d.removed.is_empty());
}
