// AC#14: README.md describes the commands, the patterns and the exit codes.
// The README must mention snap, diff, --ignore, --json, pattern rules and
// exit codes 0, 1 and 2.

use std::path::PathBuf;

fn readme() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("README.md");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("README.md must exist at {}: {}", path.display(), e))
}

#[test]
fn readme_mentions_snap_and_diff_commands() {
    let text = readme();
    assert!(text.contains("snap"), "README must mention the snap command");
    assert!(text.contains("diff"), "README must mention the diff command");
}

#[test]
fn readme_mentions_ignore_and_json_flags() {
    let text = readme();
    assert!(text.contains("--ignore"), "README must mention --ignore");
    assert!(text.contains("--json"), "README must mention --json");
}

#[test]
fn readme_describes_pattern_rules() {
    let text = readme().to_lowercase();
    assert!(
        text.contains("pattern") || text.contains("glob"),
        "README must describe pattern rules"
    );
}

#[test]
fn readme_documents_exit_codes_0_1_and_2() {
    let text = readme().to_lowercase();
    assert!(text.contains("exit"), "README must mention exit codes");
    for code in ["0", "1", "2"] {
        assert!(
            text.contains(code),
            "README must mention exit code {}",
            code
        );
    }
}
