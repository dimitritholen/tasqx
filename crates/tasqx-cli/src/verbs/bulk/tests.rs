//! Which tasks the words of a command name.

use super::*;

fn words(all: &[&str]) -> Vec<String> {
    all.iter().map(|w| w.to_string()).collect()
}

#[test]
fn numbers_are_read_apart_or_joined_and_each_task_is_named_once() {
    let id = "01a2bdab-2311-712f-874c-e6aa270562ae";
    for (given, refs) in [
        (vec!["1", "3"], vec!["1", "3"]),
        (vec!["1,3", "#4"], vec!["1", "3", "4"]),
        (vec!["3", "1", "3"], vec!["3", "1"]),
        (vec![id, "2"], vec![id, "2"]),
        (vec!["login"], vec!["login"]),
    ] {
        assert_eq!(chosen("done", &words(&given)).unwrap(), words(&refs));
    }
}

#[test]
fn a_quoted_text_of_numbers_is_no_task() {
    assert_eq!(leading_numbers(&words(&["3", "4,5", "3 4", "6"])), 2);
    assert_eq!(leading_numbers(&words(&["+2026"])), 0);
}

#[test]
fn a_word_is_quoted_as_a_shell_reads_it_back() {
    for (word, text) in [
        ("project:web", "project:web"),
        ("3 apples", "\"3 apples\""),
        ("", "\"\""),
        ("#3", "\"#3\""),
        ("5$ off", "'5$ off'"),
        ("it's $5", r"'it'\''s $5'"),
    ] {
        assert_eq!(quoted(word), text);
    }
}

#[test]
fn an_older_daemon_is_named_and_another_refusal_is_kept() {
    let old = |message: &str| {
        let message = message.to_string();
        let mut be = Backend::Played(Box::new(move |_, _| {
            Err(ApiError::bad_request(message.clone()))
        }));
        call_bulk(&mut be, &[json!({ "ref": 1 })], &[("task.done", json!({}))]).unwrap_err()
    };
    let no = old("unknown method: task.bulk — call core.capabilities for the method list");
    for part in ["nothing was changed", "daemon is older", "`tasqx daemon`"] {
        assert!(no.message.contains(part), "{part}: {}", no.message);
    }
    assert!(!no.message.contains("unknown method"), "{}", no.message);
    assert_eq!(old("another").message, "another");
}
