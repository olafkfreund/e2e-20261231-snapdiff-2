//! Glob-style ignore pattern matching.
//!
//! Syntax (AC9): `*` matches any number of characters except `/`, `?` matches
//! exactly one character except `/`. Every other character — including `[`,
//! `{`, `!` and `\` — matches itself. Matching is case-sensitive, covers the
//! whole text, and wildcards also match a leading dot.
//!
//! A pattern without `/` is matched against the name of every entry at any
//! depth; a pattern with `/` is matched against the whole relative path.

use crate::error::{Error, Result};

/// Matches `text` against the glob `pattern` as a whole.
///
/// Neither `*` nor `?` ever match `/`, so every `/` in `text` must line up
/// with a literal `/` in `pattern`. That lets us compare segment by segment.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let txt_segs: Vec<&str> = text.split('/').collect();
    pat_segs.len() == txt_segs.len()
        && pat_segs
            .iter()
            .zip(&txt_segs)
            .all(|(p, t)| segment_match(p, t))
}

/// Matches a single `/`-free segment with the classic greedy star algorithm.
fn segment_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    // Position of the last `*` seen in `p`, and the text index it was tried at.
    let mut star: Option<(usize, usize)> = None;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || (p[pi] != '*' && p[pi] == t[ti])) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            // Let the last star absorb one more character and retry.
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// A validated ignore pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    raw: String,
    anchored: bool,
}

impl Pattern {
    /// Parses a pattern. Empty patterns and ones starting or ending with `/`
    /// are rejected.
    pub fn new(raw: &str) -> Result<Self> {
        if raw.is_empty() || raw.starts_with('/') || raw.ends_with('/') {
            return Err(Error::Pattern(raw.to_string()));
        }
        Ok(Pattern {
            raw: raw.to_string(),
            anchored: raw.contains('/'),
        })
    }

    /// The pattern as given.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Whether the pattern contains `/` and is matched against whole paths.
    pub fn is_anchored(&self) -> bool {
        self.anchored
    }

    /// Whether the entry at `rel_path` (relative, `/`-separated) itself
    /// matches. Ancestors are not considered.
    pub fn matches(&self, rel_path: &str) -> bool {
        if self.anchored {
            glob_match(&self.raw, rel_path)
        } else {
            let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
            glob_match(&self.raw, name)
        }
    }
}

/// A set of ignore patterns applied together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnoreSet {
    patterns: Vec<Pattern>,
}

impl IgnoreSet {
    /// Builds a set from raw patterns, failing on the first invalid one.
    pub fn new<S: AsRef<str>>(raw: &[S]) -> Result<Self> {
        let patterns = raw
            .iter()
            .map(|p| Pattern::new(p.as_ref()))
            .collect::<Result<Vec<_>>>()?;
        Ok(IgnoreSet { patterns })
    }

    /// True when the set has no patterns.
    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// Whether the entry at `rel_path` itself matches any pattern. Use this
    /// while walking a tree, where an ignored folder is pruned before its
    /// contents are visited.
    pub fn is_ignored(&self, rel_path: &str) -> bool {
        self.patterns.iter().any(|p| p.matches(rel_path))
    }

    /// Whether `rel_path` or any of its ancestor folders matches. Use this on
    /// flat entry lists (e.g. snapshot files), where a match on a folder must
    /// leave out everything in it.
    pub fn is_ignored_with_ancestors(&self, rel_path: &str) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        rel_path
            .match_indices('/')
            .map(|(i, _)| &rel_path[..i])
            .chain(std::iter::once(rel_path))
            .any(|prefix| self.is_ignored(prefix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(p: &[&str]) -> IgnoreSet {
        IgnoreSet::new(p).unwrap()
    }

    #[test]
    fn star_matches_leading_dot_and_any_chars() {
        assert!(glob_match("*.log", "a.log"));
        assert!(glob_match("*.log", ".log"));
        assert!(glob_match("*.log", ".x.log"));
        assert!(glob_match("*", ""));
        assert!(glob_match("*", ".hidden"));
        assert!(glob_match("a*b*c", "aXbYbZc"));
        assert!(!glob_match("a*b*c", "aXbYbZ"));
    }

    #[test]
    fn star_and_question_never_cross_slash() {
        assert!(!glob_match("*.log", "a/b.log"));
        assert!(!glob_match("*", "a/b"));
        assert!(!glob_match("a?b", "a/b"));
        assert!(glob_match("a?b", "axb"));
        assert!(glob_match("?", "."));
        assert!(!glob_match("?", ""));
        assert!(!glob_match("?", "ab"));
        assert!(glob_match("?", "é"));
    }

    #[test]
    fn special_chars_are_literal() {
        for lit in ["[ab]", "{a,b}", "!x", "a\\b"] {
            assert!(glob_match(lit, lit), "{lit} should match itself");
        }
        assert!(!glob_match("[ab]", "a"));
        assert!(!glob_match("{a,b}", "a"));
        assert!(!glob_match("!x", "y"));
        assert!(!glob_match("a\\b", "ab"));
        assert!(!glob_match("a\\*", "ab"));
        assert!(glob_match("a\\*", "a\\xyz"));
    }

    #[test]
    fn case_sensitive_and_whole_text() {
        assert!(!glob_match("*.LOG", "a.log"));
        assert!(!glob_match("a", "ab"));
        assert!(!glob_match("b", "ab"));
        assert!(glob_match("a", "a"));
    }

    #[test]
    fn name_pattern_applies_at_any_depth() {
        let s = set(&["*.log"]);
        assert!(s.is_ignored("a.log"));
        assert!(s.is_ignored("a/b.log"));
        assert!(s.is_ignored("x/y/.log"));
        assert!(!s.is_ignored("a.log/keep"));
        assert!(s.is_ignored_with_ancestors("a.log/keep"));
    }

    #[test]
    fn slash_pattern_is_anchored_at_root() {
        let s = set(&["src/*.rs"]);
        assert!(s.is_ignored("src/main.rs"));
        assert!(!s.is_ignored("x/src/main.rs"));
        assert!(!s.is_ignored("src/a/b.rs"));
        assert!(!s.is_ignored("main.rs"));
        assert!(!s.is_ignored_with_ancestors("x/src/main.rs"));
    }

    #[test]
    fn folder_match_covers_contents() {
        let s = set(&["build"]);
        assert!(s.is_ignored("build"));
        assert!(s.is_ignored("x/build"));
        assert!(!s.is_ignored("x/build/out.o"));
        assert!(s.is_ignored_with_ancestors("x/build/out.o"));
        assert!(s.is_ignored_with_ancestors("build/a/b"));
        assert!(!s.is_ignored_with_ancestors("builds/a"));
        assert!(!s.is_ignored_with_ancestors("x/rebuild"));

        let s = set(&["a/b"]);
        assert!(s.is_ignored_with_ancestors("a/b/c/d"));
        assert!(!s.is_ignored_with_ancestors("z/a/b/c"));
    }

    #[test]
    fn invalid_patterns_are_errors() {
        for bad in ["", "/a", "a/", "/"] {
            match Pattern::new(bad) {
                Err(Error::Pattern(p)) => assert_eq!(p, bad),
                other => panic!("expected pattern error for {bad:?}, got {other:?}"),
            }
        }
        assert!(IgnoreSet::new(&["ok", "a/"]).is_err());
        assert!(Pattern::new("a/b").unwrap().is_anchored());
        assert!(!Pattern::new("ab").unwrap().is_anchored());
    }

    #[test]
    fn empty_set_ignores_nothing() {
        let s = IgnoreSet::default();
        assert!(s.is_empty());
        assert!(!s.is_ignored("a"));
        assert!(!s.is_ignored_with_ancestors("a/b"));
    }
}
