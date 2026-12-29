//! A person at the keyboard is a closure here; `says_yes` reads what they type.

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
    let choice = Choice::Filter("+old".into());
    let found = choice.find(be).expect("two tasks");
    let done = [("task.done", json!({}))];
    after_a_yes(be, &plain(), (&choice, &found, &done), Some(ask))
}

fn open(be: &mut Backend) -> usize {
    let found = Choice::Filter("+old".into()).read(be, u64::MAX);
    found.expect("a list").rows.len()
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

/// Answer yes after `meanwhile` ran in another terminal. The store is a file, as
/// two handles on one in memory would be two stores.
fn a_yes_after(meanwhile: impl Fn(&mut Backend)) -> (CmdOutcome, usize) {
    let dir = tasqx_scratch::dir("ask");
    let path = dir.join("tasks.db").display().to_string();
    let engine = || Backend::Local(tasqx_core::Engine::open(&path).expect("a store"));
    let (mut be, mut other) = (engine(), engine());
    for title in ["Write the report", "Call the bank"] {
        let task = json!({ "title": title, "tags": ["old"] });
        be.call("task.add", &task).expect("a task");
    }
    let outcome = finish(&mut be, &mut |_| {
        meanwhile(&mut other);
        true
    });
    let open = open(&mut be);
    (outcome, open)
}

/// Import task 2 again with `field` changed and all else, the revision too, as it is.
fn import_with(be: &mut Backend, field: &str, value: Value) {
    let mut doc = be.call("store.export", &json!({})).expect("an export");
    let tasks = doc["tasks"].as_array_mut().expect("tasks");
    tasks.retain(|task| task["short_id"] == 2);
    tasks[0][field] = value;
    be.call("store.import", &doc).expect("an import");
}

fn is_refused_for_2((outcome, open): (CmdOutcome, usize), left: usize) {
    let e = outcome.expect_err("task 2 changed");
    assert!(
        e.message.starts_with("nothing was changed: #2"),
        "{}",
        e.message
    );
    assert_eq!(open, left);
}

#[test]
fn a_task_that_changes_while_the_question_is_open_stops_all_of_it() {
    let change = json!({ "ref": 2, "set": { "priority": "H" } });
    let outcome = a_yes_after(|be| drop(be.call("task.modify", &change).expect("a change")));
    is_refused_for_2(outcome, 2);
}

#[test]
fn an_import_that_changes_a_task_at_the_same_revision_stops_it_too() {
    for (field, new) in [("title", "Close the shop"), ("priority", "H")] {
        let outcome = a_yes_after(|be| import_with(be, field, json!(new)));
        is_refused_for_2(outcome, 2);
    }
    let outcome = a_yes_after(|be| import_with(be, "tags", json!(["new"])));
    is_refused_for_2(outcome, 1);
}

#[test]
fn a_task_that_was_not_shown_is_no_obstacle_and_stays_as_it_is() {
    let new = json!({ "title": "Later", "tags": ["old"] });
    let (outcome, open) = a_yes_after(|be| drop(be.call("task.add", &new).expect("a task")));
    assert_eq!(outcome.expect("two tasks").0["count"], 2);
    assert_eq!(open, 1);
}

/// A clock that runs is no change of the task.
#[test]
fn time_that_passes_while_the_question_is_open_stops_nothing() {
    let (outcome, open) = a_yes_after(|be| import_with(be, "tracked_seconds", json!(300)));
    assert_eq!((outcome.is_ok(), open), (true, 0));
}

#[test]
fn a_filter_with_too_many_tasks_is_refused_by_the_total_of_its_first_page() {
    let read = Choice::Filter("+old".into()).read(&mut store(), 1);
    let e = read.err().expect("two tasks are more than one");
    assert!(e.message.contains("that is 2 tasks"), "{}", e.message);
}

#[test]
fn a_task_goes_by_its_id_unless_that_can_read_as_a_number() {
    let id = "9a1f3c52-0b44-4a2e-9d6f-7c5b1e08a4d1";
    for (id, sent) in [(id, json!(id)), ("7", json!(2)), ("old-7", json!(2))] {
        let row = json!({ "id": id, "short_id": 2, "_rev": 3 });
        assert_eq!(entry(&row), json!({ "ref": sent, "expected_rev": 3 }));
    }
}

#[test]
fn the_tasks_come_by_number_and_a_proposal_counts_as_left_out() {
    let mut be = store();
    import_with(&mut be, "status", json!("triage"));
    let urgent = json!({ "title": "Now", "tags": ["old"], "priority": "H" });
    be.call("task.add", &urgent).expect("a task");
    let picked = crate::verbs::bulk::pick::pick(&mut be, &["1-3".to_string()], true);
    for choice in [
        Choice::Filter("+old".into()),
        Choice::Numbers(picked.expect("a range")),
    ] {
        let found = choice.find(&mut be).expect("two tasks");
        let numbers: Vec<_> = found.rows.iter().map(|row| &row["short_id"]).collect();
        assert_eq!(numbers, [1, 3]);
        assert_eq!(found.closed, 1);
    }
}
