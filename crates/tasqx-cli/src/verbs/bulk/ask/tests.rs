//! A person at the keyboard is a closure here; `says_yes` reads what they type.

use super::super::choose::by_filter;
use super::*;
use crate::theme::default_theme;

fn store() -> Backend {
    let mut be = Backend::Local(tasqx_core::Engine::open_in_memory().expect("a store"));
    for title in ["Write the report", "Call the bank"] {
        let task = json!({ "title": title, "tags": ["old"] });
        be.call("task.add", &task).expect("a task");
    }
    be
}

fn plain() -> Ctx {
    Ctx::new(default_theme(), Caps::PLAIN)
}

fn finish(be: &mut Backend, ask: Ask) -> CmdOutcome {
    let found = by_filter(be, "+old").expect("two tasks");
    let done = [("task.done", json!({}))];
    after_a_yes(be, &plain(), (&found, &done), Some(ask))
}

fn open(be: &mut Backend) -> usize {
    by_filter(be, "+old").map_or(0, |found| found.rows.len())
}

#[test]
fn only_a_typed_yes_is_one() {
    for (typed, yes) in [
        ("y\n", true),
        ("YES\r\n", true),
        (" yes", true),
        ("\n", false),
        ("", false),
        ("n\n", false),
        ("yess\n", false),
        ("\ny\n", false),
    ] {
        assert_eq!(says_yes(typed.as_bytes()), yes, "{typed:?}");
    }
    assert!(!says_yes(&b"\xff\xfe\n"[..]));
}

#[test]
fn a_no_changes_nothing_and_a_yes_changes_what_was_shown() {
    let mut be = store();
    let e = finish(&mut be, &mut |question| {
        assert!(question.contains("Write the report"), "{question}");
        assert!(question.ends_with("Finish 2 tasks? [y/N] "), "{question}");
        false
    })
    .expect_err("a no");
    assert!(e.message.contains("nothing was changed"), "{}", e.message);
    assert_eq!(open(&mut be), 2);

    finish(&mut be, &mut |_| true).expect("a yes");
    assert_eq!(open(&mut be), 0);
}

/// Another terminal changes a task while the question waits: the store is a
/// file, as two handles on one in memory would be two stores.
#[test]
fn a_task_that_changes_while_the_question_is_open_stops_all_of_it() {
    let dir = std::env::temp_dir().join(format!("tasqx-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join("tasks.db").display().to_string();
    let engine = || Backend::Local(tasqx_core::Engine::open(&path).expect("a store"));
    let (mut be, mut other) = (engine(), engine());
    for title in ["Write the report", "Call the bank"] {
        let task = json!({ "title": title, "tags": ["old"] });
        be.call("task.add", &task).expect("a task");
    }
    let e = finish(&mut be, &mut |_| {
        let change = json!({ "ref": 2, "set": { "priority": "H" } });
        other.call("task.modify", &change).expect("a change");
        true
    })
    .expect_err("the task that changed");
    assert!(e.message.contains("#2"), "{}", e.message);
    assert_eq!(open(&mut be), 2);
    drop((be, other));
    let _ = std::fs::remove_dir_all(&dir);
}
