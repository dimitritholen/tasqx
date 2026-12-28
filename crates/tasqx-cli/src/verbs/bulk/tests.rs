//! Which words are tasks, and what a refusal of several tasks says.

use super::pick::pick;
use super::suggest::{command, flags_of};
use super::*;

fn words(all: &[&str]) -> Vec<String> {
    all.iter().map(|w| w.to_string()).collect()
}

/// A store whose tasks have these ids, numbered from 1.
fn store(ids: &'static [&'static str]) -> Backend {
    Backend::Played(Box::new(move |_, _| {
        let rows = ids.iter().zip(1..);
        let rows: Vec<_> = rows
            .map(|(id, n)| json!({ "id": id, "short_id": n }))
            .collect();
        Ok(json!({ "tasks": rows }))
    }))
}

const A: &str = "01a2bdab-2311-712f-874c-e6aa270562ae";
const B: &str = "01a2bdab-9c00-7000-8000-000000000000";

#[test]
fn the_words_at_the_front_that_name_tasks() {
    for (line, typed, taken) in [
        ("1 3 x", "1 3", 2),
        ("1,3 #4 x 5", "1 3 4", 2),
        ("3 1 3", "3 1 3", 3),
        ("+2 +3", "2", 1),
        ("02 x", "2", 1),
        ("login 3", "login 3", 2),
        (
            "2 01a2bdab-2311-712f-874c-e6aa270562ae x",
            "2 01a2bdab-2311-712f-874c-e6aa270562ae",
            2,
        ),
        ("2 01A2BDAB-23 x", "2 1", 2),
        ("2 01a2bdab231 x", "2 1", 2),
        ("2 deadbeef", "2", 1),
        ("2 01a2bda", "2", 1),
    ] {
        let line: Vec<_> = line.split(' ').collect();
        let picked = pick(&mut store(&[A, B]), &words(&line)).unwrap();
        assert_eq!(
            (picked.typed.join(" "), picked.taken),
            (typed.into(), taken),
            "{line:?}"
        );
    }
    let quoted = pick(&mut store(&[]), &words(&["2", "3 4"])).unwrap();
    assert_eq!(quoted.taken, 1);
}

#[test]
fn the_beginning_of_several_ids_is_not_guessed() {
    let no = pick(&mut store(&[A, B]), &words(&["2", "01a2bdab"]))
        .err()
        .unwrap();
    assert!(
        no.message.contains("2 tasks") && no.message.contains("#1"),
        "{}",
        no.message
    );
}

#[test]
fn a_command_is_written_as_a_shell_reads_it_back() {
    for (word, text) in [
        ("project:web", "project:web"),
        ("3 apples", "\"3 apples\""),
        ("", "\"\""),
        ("#3", "\"#3\""),
        ("5$ off", "'5$ off'"),
        ("it's $5", r"'it'\''s $5'"),
    ] {
        assert_eq!(
            command("tag", &[], &words(&[word]), &[]),
            format!("tasqx tag {text}")
        );
    }
    let flags =
        flags_of(&json!({ "actor": "a b", "force": true, "total_tokens": 5, "due": "-1d" }));
    let mut flags: Vec<_> = flags
        .iter()
        .map(|f| command("done", &[], &[], std::slice::from_ref(f)))
        .collect();
    flags.sort();
    assert_eq!(
        flags,
        [
            "tasqx done --due=-1d",
            "tasqx done --force",
            "tasqx done --holder \"a b\"",
            "tasqx done --total-tokens 5"
        ]
    );
}

fn refused(e: ApiError) -> ApiError {
    let mut be = Backend::Played(Box::new(move |_, _| {
        Err(ApiError::new(e.code, e.message.clone(), e.data.clone()))
    }));
    call_bulk(&mut be, &[json!({ "ref": 1 })], &[("task.done", json!({}))]).unwrap_err()
}

#[test]
fn an_older_daemon_is_named_and_another_refusal_is_kept() {
    let no = refused(ApiError::bad_request(
        "unknown method: task.bulk — call core.capabilities for the method list",
    ));
    for part in ["nothing was changed", "daemon is older", "`tasqx daemon`"] {
        assert!(no.message.contains(part), "{part}: {}", no.message);
    }
    assert!(!no.message.contains("unknown method"), "{}", no.message);
    assert_eq!(refused(ApiError::bad_request("another")).message, "another");
}

#[test]
fn every_task_that_refuses_is_named_however_many_there_are() {
    let row = |n: i64| json!({ "short_id": n, "message": if n % 2 == 0 { "even" } else { "odd" } });
    let mut rows: Vec<_> = (1..=30).map(row).collect();
    rows.push(json!({ "short_id": null, "message": "no task 99" }));
    let data = json!({ "refused": rows });
    let no = refused(ApiError::new(
        ErrorCode::Conflict,
        "cut",
        Some(data.clone()),
    ));
    for n in 1..=30 {
        assert!(
            no.message.contains(&format!("#{n}")),
            "#{n}: {}",
            no.message
        );
    }
    assert_eq!(no.message.matches("odd").count(), 1);
    assert!(no.message.ends_with("; no task 99"), "{}", no.message);
    assert_eq!((no.code, no.data), (ErrorCode::Conflict, Some(data)));
}
