// AC#9: In a pattern, * and ? do not match /; other characters are literal;
// an empty pattern or one with a leading/trailing / is an error.
// Also: case-sensitive, leading dot matched, name patterns match at any depth,
// patterns with / are anchored, a matched folder leaves out its contents.

use snapdiff::error::Error;
use snapdiff::pattern::{glob_match, IgnoreSet, Pattern};

#[test]
fn star_does_not_match_slash() {
    assert!(glob_match("*.log", "a.log"), "star matches plain name");
    assert!(!glob_match("*.log", "a/b.log"), "star must not cross /");
    assert!(!glob_match("*", "a/b"), "lone star must not cross /");
}

#[test]
fn question_matches_one_char_but_not_slash() {
    assert!(glob_match("a?b", "axb"));
    assert!(!glob_match("a?b", "a/b"), "? must not match /");
    assert!(!glob_match("?", ""), "? needs exactly one char");
    assert!(!glob_match("?", "ab"), "? matches only one char");
}

#[test]
fn wildcards_match_leading_dot() {
    assert!(glob_match("*.log", ".log"));
    assert!(glob_match("*", ".hidden"));
    assert!(glob_match("?", "."));
}

#[test]
fn other_characters_are_literal() {
    for lit in ["[ab]", "{a,b}", "!x", "a\\b"] {
        assert!(glob_match(lit, lit), "{lit} should match itself");
    }
    assert!(!glob_match("[ab]", "a"));
    assert!(!glob_match("{a,b}", "a"));
    assert!(!glob_match("a\\b", "ab"));
}

#[test]
fn matching_is_case_sensitive_and_whole_text() {
    assert!(!glob_match("*.LOG", "a.log"));
    assert!(glob_match("*.log", "a.log"));
    assert!(!glob_match("a", "ab"));
    assert!(!glob_match("b", "ab"));
}

#[test]
fn name_pattern_matches_at_any_depth() {
    let s = IgnoreSet::new(&["*.log"]).unwrap();
    assert!(s.is_ignored("a.log"));
    assert!(s.is_ignored("a/b/c.log"));
    assert!(!s.is_ignored("a/b/c.txt"));
}

#[test]
fn pattern_with_slash_is_anchored_at_root() {
    let s = IgnoreSet::new(&["src/*.rs"]).unwrap();
    assert!(s.is_ignored("src/main.rs"));
    assert!(!s.is_ignored("x/src/main.rs"));
    assert!(!s.is_ignored("src/a/b.rs"));
    assert!(Pattern::new("src/*.rs").unwrap().is_anchored());
    assert!(!Pattern::new("*.rs").unwrap().is_anchored());
}

#[test]
fn matched_folder_excludes_its_contents() {
    let s = IgnoreSet::new(&["build"]).unwrap();
    assert!(s.is_ignored("x/build"));
    assert!(s.is_ignored_with_ancestors("x/build/out.o"));
    assert!(s.is_ignored_with_ancestors("build/a/b"));
    assert!(!s.is_ignored_with_ancestors("builds/a"));
}

#[test]
fn invalid_patterns_are_rejected() {
    for bad in ["", "/a", "a/", "/"] {
        match Pattern::new(bad) {
            Err(Error::Pattern(p)) => assert_eq!(p, bad),
            other => panic!("expected pattern error for {bad:?}, got {other:?}"),
        }
    }
    assert!(IgnoreSet::new(&["ok", "a/"]).is_err());
    assert!(Pattern::new("a/b").is_ok());
}
