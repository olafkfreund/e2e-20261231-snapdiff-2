// AC#4: diff compares by path and content only (SHA-256); the same content
// with a new modification time is not a change. `compare` takes
// (path, size, sha256) triples, so mtime never enters the comparison.

use snapdiff::diff::compare;

const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const H3: &str = "3333333333333333333333333333333333333333333333333333333333333333";

const H4: &str = "4444444444444444444444444444444444444444444444444444444444444444";

#[test]
fn reports_added_removed_and_changed_by_path_and_sha256() {
    let old = vec![("keep.txt", 1u64, H1), ("gone.txt", 2, H2), ("edit.txt", 3, H1)];
    let new = vec![("keep.txt", 1u64, H1), ("edit.txt", 3, H3), ("fresh.txt", 4, H4)];
    let d = compare(old, new);
    assert_eq!(d.added, vec!["fresh.txt".to_string()], "added");
    assert_eq!(d.removed, vec!["gone.txt".to_string()], "removed");
    assert_eq!(d.changed, vec!["edit.txt".to_string()], "changed");
}

#[test]
fn same_content_is_not_a_change_even_if_mtime_differs() {
    // mtime is not part of the compared data: identical path, size and
    // SHA-256 on both sides represents a file that was only touched.
    let old = vec![("touched.txt", 5u64, H1)];
    let new = vec![("touched.txt", 5u64, H1)];
    let d = compare(old, new);
    assert!(d.is_empty(), "touched-only file must yield no differences");
    assert!(d.changed.is_empty());
}

#[test]
fn both_sides_empty_yield_no_differences() {
    let d = compare(Vec::<(&str, u64, &str)>::new(), Vec::<(&str, u64, &str)>::new());
    assert!(d.is_empty());
}

#[test]
fn different_content_same_size_is_changed() {
    let d = compare(vec![("f", 7u64, H1)], vec![("f", 7u64, H2)]);
    assert_eq!(d.changed, vec!["f".to_string()]);
    assert!(d.added.is_empty());
    assert!(d.removed.is_empty());
}
