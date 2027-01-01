// AC#7: Without --json, diff prints one line per difference, grouped and
// sorted (byte order of paths); nothing at all when there are no differences.

use snapdiff::diff::{Diff, compare};

const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const HE: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

type Entry = (&'static str, u64, &'static str);

fn run(old: &[Entry], new: &[Entry]) -> Diff {
    compare(old.iter().copied(), new.iter().copied())
}

#[test]
fn text_is_empty_without_differences() {
    let files = [("a", 1, H1), ("b/c", 2, H2), ("e", 0, HE)];
    assert_eq!(run(&files, &files).render_text(), "", "no differences, no output");
    assert_eq!(run(&[], &[]).render_text(), "", "both sides empty, no output");
}

#[test]
fn text_has_one_line_per_difference_grouped() {
    let r = run(
        &[("gone", 1, H1), ("mod", 1, H1), ("from", 2, H2)],
        &[("mod", 1, H2), ("to", 2, H2), ("new", 0, HE)],
    );
    assert_eq!(
        r.render_text(),
        "added: new\nremoved: gone\nchanged: mod\nmoved: from -> to\n"
    );
}

#[test]
fn text_lines_sorted_by_path_bytes() {
    let r = run(
        &[],
        &[("a/b", 1, H1), ("a", 1, H2), ("a.txt", 1, H2), ("B", 1, H1)],
    );
    assert_eq!(
        r.render_text(),
        "added: B\nadded: a\nadded: a.txt\nadded: a/b\n"
    );
}

#[test]
fn text_moves_sorted_by_source_path() {
    let r = run(&[("b", 1, H1), ("a", 1, H2)], &[("x", 1, H1), ("y", 1, H2)]);
    assert_eq!(r.render_text(), "moved: a -> y\nmoved: b -> x\n");
}
