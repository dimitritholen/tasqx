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

/// A corrects and undoes that, and B, that has not heard of the undo, corrects
/// the correction. A lets go of its counts for that, and then B undoes it too.
fn undo_both(a: &Engine, b: &Engine) {
    count(a, 100, true);
    merge_into(b, a);
    a.event_revert_with(&json!({})).expect("undo");
    tick(&[a, b]);
    count(b, 90, true);
    merge_into(a, b);
    assert_eq!(counts(a), [90]);
    b.event_revert_with(&json!({})).expect("undo");
}

/// Two machines after [`undo_both`], with `more` counts beside the wrong one.
fn both_undone(more: &[i64]) -> (Engine, Engine) {
    let (a, b) = both_wrong();
    for n in more {
        count(&a, *n, false);
    }
    undo_both(&a, &b);
    (a, b)
}

/// By then no store has the first counts as a row: they come from the log.
#[test]
fn two_chained_corrections_both_undone_give_the_first_counts_back() {
    let (a, b) = both_wrong();
    let rows = |e: &Engine| e.task_get(&json!({ "ref": 1 })).expect("task")["tokens"].clone();
    let first = rows(&a);
    undo_both(&a, &b);
    assert_eq!(settled(&a, &b), [4_200]);
    assert_eq!(rows(&a), first, "the count it was, with its id and day");

    let (a, b) = both_undone(&[7, 8]);
    assert_eq!(settled(&a, &b), [7, 8, 4_200]);
}

/// Removed after the undos, or on a third machine before anybody corrected it.
#[test]
fn a_first_count_that_was_removed_does_not_come_back_with_the_undos() {
    let remove = |e: &Engine| {
        let row = e.task_get(&json!({ "ref": 1 })).expect("task")["tokens"][0]["id"].clone();
        e.token_remove(&json!({ "measurement_id": row }))
            .expect("remove");
    };
    let (a, b) = both_undone(&[7]);
    assert_eq!(settled(&a, &b), [7, 4_200]);
    remove(&a);
    assert_eq!(settled(&a, &b), [7]);

    let c = Engine::open_in_memory().expect("open");
    let (a, b) = both_wrong();
    merge_into(&c, &a);
    remove(&c);
    undo_both(&a, &b);
    settled(&a, &c);
    assert_eq!(settled(&b, &c), Vec::<i64>::new());
    assert_eq!(settled(&a, &b), Vec::<i64>::new());
}

/// A correction on a third machine still goes back to the first count.
#[test]
fn a_first_count_that_another_correction_replaces_stays_gone_after_the_undos() {
    let c = Engine::open_in_memory().expect("open");
    let (a, b) = both_wrong();
    merge_into(&c, &a);
    count(&a, 100, true);
    merge_into(&b, &a);
    a.event_revert_with(&json!({})).expect("undo");
    count(&c, 80, true);
    tick(&[&a, &b, &c]);
    count(&b, 90, true);
    merge_into(&a, &b);
    b.event_revert_with(&json!({})).expect("undo");
    assert_eq!(settled(&a, &b), [4_200], "neither knows of c");
    settled(&a, &c);
    assert_eq!(settled(&b, &c), [80]);
    assert_eq!(settled(&a, &b), [80]);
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

/// D191: every one of `stores` completed one repeating task, in this order, so
/// each has its own copy of the next one. The ids of those copies, lowest first,
/// and a fold keeps the lowest.
fn spawned_by(stores: &[&Engine]) -> Vec<Value> {
    let first = stores[0];
    first
        .task_add(&json!({ "title": "r", "due": "2030-01-01", "recurrence": "daily" }))
        .expect("add");
    for other in &stores[1..] {
        merge_into(other, first);
    }
    let next = |e: &&Engine| {
        tick(stores);
        e.task_done(&json!({ "ref": 1 })).expect("done")["spawned"]["id"].clone()
    };
    let ids: Vec<Value> = stores.iter().map(next).collect();
    tick(stores);
    ids
}

fn open(n: usize) -> Vec<Engine> {
    let one = |_| Engine::open_in_memory().expect("open");
    (0..n).map(one).collect()
}

/// As [`count`], on the task with this id.
fn count_on(e: &Engine, task: &Value, input: i64, correct: bool) -> Value {
    e.token_add(&json!({
        "ref": task, "tool": "t", "source": "self-report", "confidence": "medium",
        "input_tokens": input, "correct": correct,
    }))
    .expect("token.add")["measurement"]
        .clone()
}

/// As [`counts`], of the task with this id.
fn held(e: &Engine, task: &Value) -> Vec<Value> {
    let task = e.task_get(&json!({ "ref": task })).expect("task");
    let rows = task["tokens"].as_array().expect("tokens").clone();
    rows.iter().map(|m| m["input_tokens"].clone()).collect()
}

/// The count moved to the copy that stays, under another id, and was corrected
/// there, while the other machine still has the copy with the wrong one.
#[test]
fn a_count_corrected_after_a_fold_does_not_come_back_with_the_folded_copy() {
    let stores = open(2);
    let (a, b) = (&stores[0], &stores[1]);
    let ids = spawned_by(&[a, b]);
    count_on(b, &ids[1], 4_200, false);
    merge_into(a, b);
    count_on(a, &ids[0], 100, true);
    assert_eq!(held(a, &ids[0]), [100]);
    for _ in 0..2 {
        merge_into(a, b);
        assert_eq!(held(a, &ids[0]), [100], "a, after b's copy");
        merge_into(b, a);
        assert_eq!(held(b, &ids[0]), [100], "b");
    }
}

/// Two folds: the copy on which it was corrected or removed is folded away too,
/// and then the first machine's old copy comes once more.
#[test]
fn a_count_taken_away_after_a_fold_stays_gone_after_the_next_fold() {
    for remove in [false, true] {
        let stores = open(3);
        let (c, a, b) = (&stores[0], &stores[1], &stores[2]);
        let ids = spawned_by(&[c, a, b]);
        count_on(b, &ids[2], 4_200, false);
        merge_into(a, b);
        let left = if remove {
            let task = a.task_get(&json!({ "ref": ids[1] })).expect("task");
            let folded = &task["tokens"][0]["id"];
            a.token_remove(&json!({ "measurement_id": folded }))
                .expect("remove");
            vec![]
        } else {
            count_on(a, &ids[1], 100, true);
            vec![json!(100)]
        };
        merge_into(a, c);
        assert_eq!(held(a, &ids[0]), left, "remove: {remove}");
        merge_into(a, b);
        assert_eq!(held(a, &ids[0]), left, "remove: {remove}");
        merge_into(c, a);
        merge_into(c, b);
        assert_eq!(held(c, &ids[0]), left, "remove: {remove}");
    }
}

/// A correction that comes back from the log after a fold comes back under the
/// id that the fold gave it. Under its old one, the next copy from the machine
/// that made it would hold one id on two tasks, and that is refused.
#[test]
fn a_correction_back_from_the_log_after_a_fold_leaves_every_copy_mergeable() {
    let stores = open(3);
    let (a, b, c) = (&stores[0], &stores[1], &stores[2]);
    let ids = spawned_by(&[a, b]);
    count_on(b, &ids[1], 123, false);
    merge_into(c, b);
    count_on(b, &ids[1], 85, true);
    merge_into(a, b);
    let task = |e: &Engine| e.task_get(&json!({ "ref": ids[0] })).expect("task");
    let before = task(a)["tokens"].clone();
    tick(&[a, b, c]);
    count_on(c, &ids[1], 75, true);
    merge_into(a, c);
    assert_eq!(held(a, &ids[0]), [75]);
    c.event_revert_with(&json!({})).expect("undo");
    merge_into(a, c);
    assert_eq!(
        task(a)["tokens"],
        before,
        "the same count, with the same id"
    );
    merge_into(a, b);
    assert_eq!(held(a, &ids[0]), [85]);
    merge_into(b, a);
    merge_into(c, a);
    assert_eq!(held(b, &ids[0]), [85]);
    assert_eq!(held(c, &ids[0]), [85]);
}

/// The same two undos with a fold in between: the first count comes back once,
/// under the id that the fold gives it, and a copy from before the fold adds none.
#[test]
fn chained_corrections_both_undone_across_a_fold_give_the_first_count_back() {
    let stores = open(3);
    let (a, b, c) = (&stores[0], &stores[1], &stores[2]);
    let ids = spawned_by(&[a, b]);
    count_on(b, &ids[1], 4_200, false);
    count_on(b, &ids[1], 100, true);
    merge_into(c, b);
    b.event_revert_with(&json!({})).expect("undo");
    let old = Engine::open_in_memory().expect("open");
    merge_into(&old, b);
    tick(&[a, b, c]);
    count_on(c, &ids[1], 90, true);
    merge_into(b, c);
    assert_eq!(held(b, &ids[1]), [90]);
    c.event_revert_with(&json!({})).expect("undo");
    // b folds its copy into a's, and only then hears of the second undo.
    merge_into(b, a);
    assert_eq!(held(b, &ids[0]), [90]);
    merge_into(b, c);
    assert_eq!(held(b, &ids[0]), [4_200]);
    for from in [&old, c, b, &old] {
        merge_into(a, from);
    }
    assert_eq!(held(a, &ids[0]), [4_200]);
    merge_into(c, a);
    assert_eq!(held(c, &ids[0]), [4_200]);
    let task = |e: &Engine| e.task_get(&json!({ "ref": ids[0] })).expect("task");
    assert_eq!(task(a)["tokens"], task(b)["tokens"]);
    assert_eq!(task(a)["tokens"], task(c)["tokens"]);
}

/// The key is this machine's own, so no document has it, and it still answers
/// here after an undo.
#[test]
fn no_document_carries_an_idempotency_key() {
    let e = Engine::open_in_memory().expect("open");
    e.task_add(&json!({ "title": "t" })).expect("add");
    let keyed = |input: i64, key: &str, correct: bool| {
        json!({
            "ref": 1, "tool": "t", "source": "self-report", "confidence": "medium",
            "input_tokens": input, "correct": correct, "idempotency_key": key,
        })
    };
    e.token_add(&keyed(4_200, "key-one", false)).expect("add");
    e.token_add(&keyed(100, "key-two", true)).expect("correct");
    e.token_add(&keyed(90, "key-three", true)).expect("correct");
    let clean = |when: &str| {
        let doc = e.store_export(&json!({})).expect("export").to_string();
        assert!(!doc.contains("key-"), "{when}: {doc}");
    };
    clean("corrected");
    e.event_revert_with(&json!({})).expect("undo");
    clean("undone");
    for (key, correct) in [("key-one", false), ("key-two", true)] {
        e.token_add(&keyed(4_200, key, correct)).expect("a retry");
        assert_eq!(counts(&e), [100], "{key}");
    }
}
