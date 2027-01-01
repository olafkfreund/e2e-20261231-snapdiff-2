//! Comparison of two snapshots.
//!
//! The comparison is pure: it takes the entries of both sides as
//! `(path, size, sha256)` triples and produces a [`Diff`]. All lists are
//! sorted by the UTF-8 bytes of the path (Rust's `str` ordering), so `B`
//! comes before `a` and `a.txt` before `a/b`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::Serialize;

/// A file that exists only in the old side at `from` and only in the new
/// side at `to`, with the same (non-empty) content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// The differences between an old and a new set of files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Diff {
    /// Paths only in the new side (and not the target of a move), sorted.
    pub added: Vec<String>,
    /// Paths only in the old side (and not the source of a move), sorted.
    pub removed: Vec<String>,
    /// Paths on both sides with a different SHA-256, sorted.
    pub changed: Vec<String>,
    /// Moved files, sorted by `from`.
    pub moved: Vec<Move>,
}

/// Size and SHA-256 of one file.
type Info<'a> = (u64, &'a str);

fn collect<'a, I>(entries: I) -> BTreeMap<&'a str, Info<'a>>
where
    I: IntoIterator<Item = (&'a str, u64, &'a str)>,
{
    entries
        .into_iter()
        .map(|(path, size, sha)| (path, (size, sha)))
        .collect()
}

/// Compares `old` with `new`. Each item is `(path, size, sha256)`.
///
/// Rules:
/// - `changed`: path on both sides with a different SHA-256.
/// - A path only in `old` and a path only in `new` with the same SHA-256
///   is a move. When several such paths share one content, the sorted old
///   paths are paired with the sorted new paths, first with first; the
///   rest stay removed or added.
/// - Empty files (size 0) are never paired.
/// - A path present on both sides never takes part in a move.
pub fn compare<'a, O, N>(old: O, new: N) -> Diff
where
    O: IntoIterator<Item = (&'a str, u64, &'a str)>,
    N: IntoIterator<Item = (&'a str, u64, &'a str)>,
{
    let old = collect(old);
    let new = collect(new);

    let mut changed = Vec::new();
    let mut only_old: Vec<(&str, Info)> = Vec::new();
    for (&path, &info) in &old {
        match new.get(path) {
            Some(&(_, new_sha)) => {
                if new_sha != info.1 {
                    changed.push(path.to_string());
                }
            }
            None => only_old.push((path, info)),
        }
    }
    let only_new: Vec<(&str, Info)> = new
        .iter()
        .filter(|(path, _)| !old.contains_key(*path))
        .map(|(&path, &info)| (path, info))
        .collect();

    // Sorted old-only paths per non-empty content, consumed in order.
    let mut candidates: HashMap<&str, VecDeque<&str>> = HashMap::new();
    for &(path, (size, sha)) in &only_old {
        if size > 0 {
            candidates.entry(sha).or_default().push_back(path);
        }
    }

    let mut moved = Vec::new();
    let mut added = Vec::new();
    let mut paired_old: HashSet<&str> = HashSet::new();
    for &(path, (size, sha)) in &only_new {
        let from = if size > 0 {
            candidates.get_mut(sha).and_then(|q| q.pop_front())
        } else {
            None
        };
        match from {
            Some(from) => {
                paired_old.insert(from);
                moved.push(Move {
                    from: from.to_string(),
                    to: path.to_string(),
                });
            }
            None => added.push(path.to_string()),
        }
    }

    let removed = only_old
        .iter()
        .filter(|(path, _)| !paired_old.contains(path))
        .map(|(path, _)| path.to_string())
        .collect();
    moved.sort_by(|a, b| a.from.cmp(&b.from));

    Diff {
        added,
        removed,
        changed,
        moved,
    }
}

impl Diff {
    /// True when there are no differences at all.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
            && self.moved.is_empty()
    }

    /// Text form: one line per difference, each ended by `\n`, grouped as
    /// `added`, `removed`, `changed`, `moved`. Empty string when no
    /// differences.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        for p in &self.added {
            out.push_str(&format!("added: {p}\n"));
        }
        for p in &self.removed {
            out.push_str(&format!("removed: {p}\n"));
        }
        for p in &self.changed {
            out.push_str(&format!("changed: {p}\n"));
        }
        for m in &self.moved {
            out.push_str(&format!("moved: {} -> {}\n", m.from, m.to));
        }
        out
    }

    /// JSON form: one object with exactly `added`, `removed`, `changed` and
    /// `moved`, followed by a newline.
    pub fn render_json(&self) -> String {
        // Serializing plain strings and vectors cannot fail.
        let mut s = serde_json::to_string(self).expect("Diff serializes to JSON");
        s.push('\n');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const HE: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn d(
        old: &[(&'static str, u64, &'static str)],
        new: &[(&'static str, u64, &'static str)],
    ) -> Diff {
        compare(old.iter().copied(), new.iter().copied())
    }

    fn mv(from: &str, to: &str) -> Move {
        Move {
            from: from.into(),
            to: to.into(),
        }
    }

    #[test]
    fn identical_is_empty() {
        let files = [("a", 1, H1), ("b/c", 2, H2), ("e", 0, HE)];
        let r = d(&files, &files);
        assert!(r.is_empty());
        assert_eq!(r.render_text(), "");
        assert_eq!(r, Diff::default());
    }

    #[test]
    fn both_empty() {
        let r = d(&[], &[]);
        assert!(r.is_empty());
        assert_eq!(
            r.render_json(),
            "{\"added\":[],\"removed\":[],\"changed\":[],\"moved\":[]}\n"
        );
    }

    #[test]
    fn added_removed_changed() {
        let r = d(&[("a", 1, H1), ("b", 1, H1)], &[("b", 1, H2), ("c", 1, H2)]);
        assert_eq!(r.added, vec!["c"]);
        assert_eq!(r.removed, vec!["a"]);
        assert_eq!(r.changed, vec!["b"]);
        assert!(r.moved.is_empty());
        assert!(!r.is_empty());
    }

    #[test]
    fn same_content_new_path_is_move() {
        let r = d(&[("old.txt", 3, H1)], &[("new/place.txt", 3, H1)]);
        assert_eq!(r.moved, vec![mv("old.txt", "new/place.txt")]);
        assert!(r.added.is_empty());
        assert!(r.removed.is_empty());
        assert!(r.changed.is_empty());
        assert_eq!(r.render_text(), "moved: old.txt -> new/place.txt\n");
    }

    #[test]
    fn three_old_two_new_same_hash() {
        let r = d(
            &[("o3", 5, H1), ("o1", 5, H1), ("o2", 5, H1)],
            &[("n2", 5, H1), ("n1", 5, H1)],
        );
        assert_eq!(r.moved, vec![mv("o1", "n1"), mv("o2", "n2")]);
        assert_eq!(r.removed, vec!["o3"]);
        assert!(r.added.is_empty());
    }

    #[test]
    fn two_old_three_new_same_hash() {
        let r = d(
            &[("o1", 5, H1), ("o2", 5, H1)],
            &[("n3", 5, H1), ("n1", 5, H1), ("n2", 5, H1)],
        );
        assert_eq!(r.moved, vec![mv("o1", "n1"), mv("o2", "n2")]);
        assert_eq!(r.added, vec!["n3"]);
        assert!(r.removed.is_empty());
    }

    #[test]
    fn moves_sorted_by_from() {
        // New path order differs from old path order across contents.
        let r = d(&[("b", 1, H1), ("a", 1, H2)], &[("x", 1, H1), ("y", 1, H2)]);
        assert_eq!(r.moved, vec![mv("a", "y"), mv("b", "x")]);
    }

    #[test]
    fn empty_files_never_paired() {
        let r = d(&[("empty1", 0, HE)], &[("empty2", 0, HE)]);
        assert!(r.moved.is_empty());
        assert_eq!(r.added, vec!["empty2"]);
        assert_eq!(r.removed, vec!["empty1"]);
    }

    #[test]
    fn copy_is_added() {
        let r = d(&[("a", 4, H1)], &[("a", 4, H1), ("b", 4, H1)]);
        assert_eq!(r.added, vec!["b"]);
        assert!(r.moved.is_empty());
        assert!(r.removed.is_empty());
        assert!(r.changed.is_empty());
    }

    #[test]
    fn swap_is_two_changed() {
        let r = d(&[("a", 4, H1), ("b", 4, H2)], &[("a", 4, H2), ("b", 4, H1)]);
        assert_eq!(r.changed, vec!["a", "b"]);
        assert!(r.moved.is_empty());
        assert!(r.added.is_empty());
        assert!(r.removed.is_empty());
    }

    #[test]
    fn existing_path_not_used_as_move_source() {
        // "a" changed; its old content now appears at "b": not a move.
        let r = d(&[("a", 4, H1)], &[("a", 4, H2), ("b", 4, H1)]);
        assert_eq!(r.changed, vec!["a"]);
        assert_eq!(r.added, vec!["b"]);
        assert!(r.moved.is_empty());
    }

    #[test]
    fn byte_order_sorting() {
        let r = d(
            &[],
            &[("a/b", 1, H1), ("a", 1, H2), ("a.txt", 1, H2), ("B", 1, H1)],
        );
        assert_eq!(r.added, vec!["B", "a", "a.txt", "a/b"]);
    }

    #[test]
    fn text_group_order() {
        let r = d(
            &[("gone", 1, H1), ("mod", 1, H1), ("from", 2, H2)],
            &[("mod", 1, H2), ("to", 2, H2), ("new", 0, HE)],
        );
        assert_eq!(
            r.render_text(),
            "added: new\nremoved: gone\nchanged: mod\nmoved: from -> to\n"
        );
    }

    #[test]
    fn json_shape() {
        let r = d(&[("a", 1, H1), ("x", 1, H2)], &[("b", 1, H1), ("y", 0, HE)]);
        let json = r.render_json();
        assert!(json.ends_with('\n'));
        assert_eq!(json.matches('\n').count(), 1);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let obj = v.as_object().unwrap();
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, vec!["added", "changed", "moved", "removed"]);
        assert_eq!(obj["added"], serde_json::json!(["y"]));
        assert_eq!(obj["removed"], serde_json::json!(["x"]));
        assert_eq!(obj["changed"], serde_json::json!([]));
        let moved = obj["moved"].as_array().unwrap();
        assert_eq!(moved.len(), 1);
        let m = moved[0].as_object().unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m["from"], "a");
        assert_eq!(m["to"], "b");
    }
}
