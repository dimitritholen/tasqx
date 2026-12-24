//! D375: a corrected token count over a merge. Two machines, and the total is
//! never the sum of the wrong count and the right one.

use super::*;

/// Report `input` tokens on task 1 of `e`, as the shell does on both machines.
fn count(e: &Engine, input: i64, correct: bool) -> Value {
    e.token_add(&json!({
        "ref": 1, "tool": "t", "source": "self-report", "confidence": "medium",
        "input_tokens": input, "correct": correct,
    }))
    .expect("token.add")["measurement"]
        .clone()
}

/// The input counts on task 1, lowest first.
fn counts(e: &Engine) -> Vec<i64> {
    let task = e.task_get(&json!({ "ref": 1 })).expect("task");
    let rows = task["tokens"].as_array().expect("tokens");
    let mut all: Vec<i64> = rows
        .iter()
        .map(|m| m["input_tokens"].as_i64().expect("a count"))
        .collect();
    all.sort_unstable();
    all
}

/// Two machines that both hold one task with a count of 4,200.
fn both_wrong() -> (Engine, Engine) {
    let a = Engine::open_in_memory().expect("open a");
    let b = Engine::open_in_memory().expect("open b");
    a.task_add(&json!({ "title": "shared" })).expect("add");
    count(&a, 4_200, false);
    merge_into(&b, &a);
    tick(&[&a, &b]);
    (a, b)
}

/// Merge both ways, twice, and answer what both hold.
fn settled(a: &Engine, b: &Engine) -> Vec<i64> {
    for _ in 0..2 {
        merge_into(a, b);
        merge_into(b, a);
    }
    assert_eq!(counts(a), counts(b), "both machines hold the same");
    counts(a)
}

#[test]
fn a_correction_on_one_machine_reaches_the_other_and_never_sums() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    let brought = merge_into(&b, &a);
    assert_eq!(counts(&b), [100], "{brought}");
    assert_eq!(settled(&a, &b), [100]);
}

/// The other machine's old copy arrives first, as with a shared folder that
/// still holds what was pushed before the correction.
#[test]
fn an_older_copy_does_not_bring_the_wrong_count_back() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    let events = a.event_list(&json!({ "limit": 100 })).unwrap()["count"].clone();
    merge_into(&a, &b);
    assert_eq!(counts(&a), [100]);
    let after = a.event_list(&json!({ "limit": 100 })).unwrap()["count"].clone();
    assert_eq!(after, events, "a merge that brings nothing writes nothing");
}

#[test]
fn two_corrections_of_one_count_leave_the_later_one() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    tick(&[&a, &b]);
    count(&b, 90, true);
    assert_eq!(settled(&a, &b), [90]);
}

/// A second correction here is later than one of the same count there, however
/// many steps it took.
#[test]
fn a_chain_of_corrections_meets_one_of_the_first_count() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    tick(&[&a, &b]);
    count(&b, 90, true);
    tick(&[&a, &b]);
    count(&a, 80, true);
    assert_eq!(settled(&a, &b), [80]);
}

/// Spend that the correcting machine did not know of is no part of the count
/// it corrected.
#[test]
fn a_count_added_elsewhere_meanwhile_stays() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    count(&b, 7, false);
    assert_eq!(settled(&a, &b), [7, 100]);
}

#[test]
fn an_undone_correction_is_undone_on_both_machines() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    merge_into(&b, &a);
    assert_eq!(counts(&b), [100]);
    a.event_revert_with(&json!({})).expect("undo");
    assert_eq!(settled(&a, &b), [4_200]);
}

/// The other machine corrected the correction before it heard of the undo: its
/// count is the later word on the same spend.
#[test]
fn a_correction_of_an_undone_correction_does_not_add_to_the_restored_count() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    merge_into(&b, &a);
    a.event_revert_with(&json!({})).expect("undo");
    tick(&[&a, &b]);
    count(&b, 90, true);
    assert_eq!(settled(&a, &b), [90]);
}

/// The losing correction is taken out here, and then the winning one is undone
/// where it was made: the other one stands again, from the log.
#[test]
fn undoing_the_later_correction_brings_the_earlier_one_back() {
    let (a, b) = both_wrong();
    count(&a, 100, true);
    tick(&[&a, &b]);
    count(&b, 90, true);
    merge_into(&a, &b);
    assert_eq!(counts(&a), [90]);
    b.event_revert_with(&json!({})).expect("undo");
    assert_eq!(settled(&a, &b), [100]);
}

/// A person took the corrected count away. The log still has it, and a merge
/// must not take that for a count that is missing.
#[test]
fn a_removed_correction_stays_removed() {
    let (a, b) = both_wrong();
    let fixed = count(&a, 100, true);
    merge_into(&b, &a);
    a.token_remove(&json!({ "measurement_id": fixed["id"] }))
        .expect("remove");
    assert_eq!(settled(&a, &b), Vec::<i64>::new());
}

/// D191: both completed one repeating task, so there were two copies of the next
/// one. The count moved to the copy that stays, under another id, and was
/// corrected there, while the other machine still has the copy with the wrong one.
#[test]
fn a_count_corrected_after_a_fold_does_not_come_back_with_the_folded_copy() {
    let a = Engine::open_in_memory().expect("open a");
    let b = Engine::open_in_memory().expect("open b");
    a.task_add(&json!({ "title": "r", "due": "2030-01-01", "recurrence": "daily" }))
        .expect("add");
    merge_into(&b, &a);
    tick(&[&a, &b]);
    let next = |e: &Engine| e.task_done(&json!({ "ref": 1 })).expect("done")["spawned"].clone();
    // The lowest id stays, and that is the copy of the one that was first.
    let stays = next(&a)["id"].clone();
    tick(&[&a, &b]);
    let goes = next(&b)["id"].clone();
    let report = |e: &Engine, task: &Value, input: i64, correct: bool| {
        e.token_add(&json!({
            "ref": task, "tool": "t", "source": "self-report", "confidence": "medium",
            "input_tokens": input, "correct": correct,
        }))
        .expect("token.add");
    };
    report(&b, &goes, 4_200, false);
    merge_into(&a, &b);
    report(&a, &stays, 100, true);
    let held = |e: &Engine| {
        let task = e.task_get(&json!({ "ref": stays })).expect("task");
        let rows = task["tokens"].as_array().expect("tokens").clone();
        rows.iter()
            .map(|m| m["input_tokens"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(held(&a), [100]);
    for _ in 0..2 {
        merge_into(&a, &b);
        assert_eq!(held(&a), [100], "a, after b's copy");
        merge_into(&b, &a);
        assert_eq!(held(&b), [100], "b");
    }
}
