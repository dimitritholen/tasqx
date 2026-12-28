//! What a refusal may print as a command.

use serde_json::json;

use super::*;

fn written(tasks: &[&str], texts: &[&str], flags: Value) -> String {
    let own = |all: &[&str]| all.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    command("tag", &own(tasks), &own(texts), &flags_of(&flags))
}

#[test]
fn a_plain_command_is_written_whole() {
    let flags = json!({ "actor": "codex-1", "force": true, "total_tokens": 5 });
    assert_eq!(
        written(&["1", "3"], &["+007", "3 apples", "url"], flags),
        ": `tasqx tag 1 3 +007 \"3 apples\" url --holder codex-1 --force --total-tokens 5`"
    );
}

#[test]
fn a_part_that_is_not_plain_leaves_the_whole_command_out() {
    for text in [
        "a\"b",
        "a$b",
        "a`b",
        "a'b",
        "\\+api",
        "+api",
        "-api",
        "@team",
        "!high",
        "due:friday",
        "a!",
        "3 4",
        "",
    ] {
        assert_eq!(written(&["1"], &[text], json!({})), "", "{text}");
    }
    for value in ["@team", "O'Brien$5", "a b", "-1d", "a,b", "a\\b", ""] {
        let flags = json!({ "actor": value });
        assert_eq!(written(&["1"], &["x"], flags), "", "{value}");
    }
    let id = "01a2bdab-2311-712f-874c-e6aa270562ae";
    assert_eq!(written(&[id], &["x"], json!({})), "");
}

/// The command would go to another store, or read a word as a flag.
#[test]
fn a_call_with_globals_that_the_command_lacks_gets_none() {
    let line = |line: &str| same_store(line.split(' ').map(str::to_string));
    assert!(line("tasqx tag 1 3 --json"));
    for other in [
        "--socket /tmp/x",
        "--socket=/tmp/x",
        "--no-daemon",
        "-- --force",
    ] {
        assert!(!line(&format!("tasqx tag 1 {other}")), "{other}");
    }
}
