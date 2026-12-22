//! What is said of one or more merges, against the store they left (D355). A
//! task here is named by the number it had first, so `x9` is the one that had
//! #9.

use super::super::facts::Given;
use super::*;

/// A store that holds these tasks and notes: `(id, number)`.
struct Store<'a> {
    tasks: &'a [(&'a str, i64)],
    notes: &'a [(&'a str, i64)],
    answers: bool,
}

fn holds<'a>(tasks: &'a [(&'a str, i64)]) -> Store<'a> {
    Store {
        tasks,
        notes: &[],
        answers: true,
    }
}

impl Store<'_> {
    fn call(&self, method: &str, params: &Value) -> Result<Value, ApiError> {
        if !self.answers {
            return Err(ApiError::internal("the daemon is gone"));
        }
        let (rows, of) = match method {
            "task.get" => (self.tasks, &params["ref"]),
            _ => (self.notes, &params["id"]),
        };
        let mut rows = rows.iter();
        let row = rows.find(|(id, n)| *of == *id || *of == *n);
        let (id, n) = row.ok_or_else(|| ApiError::not_found("no such row", None))?;
        Ok(json!({
            "id": id, "short_id": n, "title": format!("task {id}"), "body": format!("note {id}"),
            "status": "active", "spawned_from": 1,
        }))
    }

    /// What is said here after `merges`, each of them answered by one run.
    fn after(&self, merges: &[Value]) -> Changed {
        let (mut facts, mut given) = (Facts::default(), Given::new());
        for merge in merges {
            facts.add(merge, &mut given);
        }
        self.say(&facts)
    }

    fn say(&self, facts: &Facts) -> Changed {
        let ask = &mut |method: &str, params: &Value| self.call(method, params);
        Names { facts, ask }.lines()
    }
}

fn moved(id: &str, from: i64, to: i64) -> Value {
    json!({ "id": id, "from": from, "to": to })
}

fn renumbered(id: &str, from: i64, to: i64) -> Value {
    json!({ "renumbered": [moved(id, from, to)] })
}

fn fold(dropped: i64, kept: i64) -> Value {
    json!({
        "dropped": dropped, "kept": kept, "spawned_from": 1,
        "dropped_id": format!("x{dropped}"), "kept_id": format!("x{kept}"),
        "dropped_status": "pending", "status": "pending", "dropped_dependencies": [],
    })
}

fn folded(dropped: i64, kept: i64) -> Value {
    json!({ "deduplicated": [fold(dropped, kept)] })
}

/// `x6` came with #3, got #6 and went into the task that is #5 here.
fn moved_and_folded() -> Value {
    json!({ "renumbered": [moved("x6", 3, 6)], "deduplicated": [fold(6, 5)] })
}

fn pairs(list: &[Value], keys: [&str; 2]) -> Vec<(i64, i64)> {
    let of = |entry: &Value| keys.map(|key| entry[key].as_i64().unwrap());
    list.iter().map(of).map(|[a, b]| (a, b)).collect()
}

fn moves(said: &Changed) -> Vec<(i64, i64)> {
    pairs(&said.tasks, ["from", "to"])
}

fn folds(said: &Changed) -> Vec<(i64, i64)> {
    pairs(&said.folds, ["dropped", "kept"])
}

#[test]
fn a_number_folded_twice_is_named_once_with_its_last_number() {
    let said = holds(&[("x4", 4)]).after(&[folded(9, 7), folded(7, 4)]);
    assert_eq!(folds(&said), [(9, 4), (7, 4)]);
    assert_eq!(said.folds[0]["kept_id"], "x4");
    assert_eq!(said.folds[0]["status"], "active", "as it is now");
}

/// #6 was given out and taken back inside one sync, so nobody noted it. The
/// number the task had where it came from is the one to explain.
#[test]
fn a_task_renumbered_and_then_folded_is_named_once_from_its_first_number() {
    let two = vec![renumbered("x6", 3, 6), folded(6, 5)];
    for merges in [two, vec![moved_and_folded()]] {
        let said = holds(&[("own", 3), ("x5", 5)]).after(&merges);
        assert_eq!(moves(&said), [(3, 5)]);
        assert_eq!(said.tasks[0]["id"], "x5");
        assert_eq!(folds(&said), []);
    }
}

#[test]
fn a_task_that_is_back_on_its_first_number_is_not_named() {
    let said = holds(&[("x2", 2)]).after(&[renumbered("x3", 2, 3), folded(3, 2)]);
    assert!(said.is_empty(), "{said:?}");
}

/// Review of PR 508, major 2: it is back on #3 after the first merge only.
#[test]
fn a_number_that_was_right_for_a_moment_is_named_at_the_end() {
    let back = json!({ "renumbered": [moved("x4", 3, 4)], "deduplicated": [fold(4, 3)] });
    let on = json!({ "renumbered": [moved("x8", 2, 8)], "deduplicated": [fold(3, 8)] });
    let said = holds(&[("own", 2), ("x8", 8)]).after(&[back, on]);
    assert_eq!(moves(&said), [(3, 8), (2, 8)]);
    assert_eq!(folds(&said), [(3, 8)]);
}

/// Major 1: the task itself is the answer, not the one it went into.
#[test]
fn a_task_that_comes_back_after_its_fold_is_named_where_it_is() {
    let merges = [folded(2, 3), renumbered("x2", 2, 5)];
    let said = holds(&[("x3", 3), ("other", 2), ("x2", 5)]).after(&merges);
    assert_eq!((moves(&said), folds(&said)), (vec![(2, 5)], vec![]));

    // It came back with the number another machine gave it: both lead to it.
    let merges = [folded(2, 3), renumbered("x2", 7, 5)];
    let said = holds(&[("x3", 3), ("other", 2), ("x2", 5)]).after(&merges);
    assert_eq!((moves(&said), folds(&said)), (vec![(7, 5), (2, 5)], vec![]));

    // On its own number, which was free: no merge says so, but the store does.
    let said = holds(&[("x3", 3), ("x2", 2)]).after(&[folded(2, 3)]);
    assert!(said.is_empty(), "{said:?}");
}

/// The survivor of the first fold was here before, so when it goes as well
/// its own number needs a word next to the one that led to it.
#[test]
fn a_survivor_that_is_folded_later_is_named_for_its_own_number_too() {
    let said = holds(&[("own", 3), ("x4", 4)]).after(&[moved_and_folded(), folded(5, 4)]);
    assert_eq!(moves(&said), [(3, 4)]);
    assert_eq!(folds(&said), [(5, 4)]);
}

/// A second snapshot, or a second attempt, brings the dropped copy back and
/// the merge folds it again, with another number when its own is taken.
#[test]
fn a_copy_that_comes_back_and_is_folded_again_is_named_once() {
    let store = holds(&[("own", 3), ("x7", 7), ("x5", 5)]);
    assert_eq!(folds(&store.after(&[folded(9, 7), folded(9, 7)])), [(9, 7)]);
    let said = store.after(&[moved_and_folded(), moved_and_folded()]);
    assert_eq!((moves(&said), folds(&said)), (vec![(3, 5)], vec![]));

    let mut again = fold(12, 7);
    again["dropped_id"] = json!("x9");
    let again = json!({ "renumbered": [moved("x9", 9, 12)], "deduplicated": [again] });
    let said = store.after(&[folded(9, 7), again]);
    assert_eq!((moves(&said), folds(&said)), (vec![], vec![(9, 7)]));
}

/// The run that gave out #6 ended, so its number can have been noted.
#[test]
fn a_number_that_an_earlier_run_gave_out_is_named_when_it_goes() {
    let mut facts = Facts::default();
    facts.add(&renumbered("x6", 3, 6), &mut Given::new());
    facts.add(&folded(6, 5), &mut Given::new());
    let said = holds(&[("own", 3), ("x5", 5)]).say(&facts);
    assert_eq!((moves(&said), folds(&said)), (vec![(3, 5)], vec![(6, 5)]));
}

#[test]
fn a_replay_is_no_new_fact() {
    let (mut facts, mut given) = (Facts::default(), Given::new());
    let merges = [folded(9, 7), moved_and_folded()];
    merges.iter().for_each(|m| facts.add(m, &mut given));
    let before = facts.clone();
    let mut given = Given::new();
    merges.iter().for_each(|m| facts.add(m, &mut given));
    assert_eq!(facts, before);
}

/// Two copies that both came with #3 and are one task now.
#[test]
fn two_copies_with_one_number_get_one_line() {
    let merges = [renumbered("x6", 3, 6), folded(6, 5), renumbered("x5", 3, 5)];
    let said = holds(&[("own", 3), ("x5", 5)]).after(&merges);
    assert_eq!(moves(&said), [(3, 5)]);
}

/// The kept task was deleted for good: nothing has either number.
#[test]
fn a_number_that_opens_nothing_is_not_named() {
    let said = holds(&[("own", 3)]).after(&[moved_and_folded(), folded(9, 7)]);
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn folds_that_lead_in_a_circle_end() {
    let said = holds(&[]).after(&[folded(9, 7), folded(7, 9)]);
    assert!(said.is_empty(), "{said:?}");
}

/// The words say that #2 "is taken here", which has to be so.
#[test]
fn a_number_nothing_has_in_the_end_is_marked_as_free() {
    let merges = [renumbered("x3", 2, 3), folded(2, 3)];
    let said = holds(&[("x3", 3)]).after(&merges);
    assert_eq!(said.tasks[0]["taken"], false);
    let said = holds(&[("x3", 3), ("new", 2)]).after(&merges);
    assert_eq!(said.tasks[0].get("taken"), None);
}

/// A dependency the fold dropped can be on a task that was folded as well, and
/// something else can have its number. One on a task that is gone has none.
#[test]
fn a_dropped_dependency_has_the_number_of_the_task_it_was_on() {
    let mut first = fold(9, 7);
    first["dropped_dependencies"] = json!([3, 8, 5]);
    first["dropped_dependency_ids"] = json!(["x3", "x8", "x5"]);
    let merges = [json!({ "deduplicated": [first] }), folded(3, 2)];
    let store = [("x7", 7), ("x2", 2), ("x8", 8), ("new", 3), ("other", 5)];
    let said = holds(&store).after(&merges);
    assert_eq!(said.folds[0]["dropped_dependencies"], json!([2, 8, null]));
}

/// An older record says only the number, which leads nowhere for certain.
#[test]
fn a_dropped_dependency_without_an_id_has_no_number() {
    let mut first = fold(9, 7);
    first["dropped_dependencies"] = json!([3]);
    let said = holds(&[("x7", 7), ("x3", 3)]).after(&[json!({ "deduplicated": [first] })]);
    assert_eq!(said.folds[0]["dropped_dependencies"], json!([null]));
}

/// Review round 2: #6 was this sync's own until the fold. The same task that
/// comes with #6 after that has it on another machine.
#[test]
fn a_number_that_comes_back_from_another_machine_is_named() {
    let said = holds(&[("own", 3), ("x5", 5)]).after(&[moved_and_folded(), folded(6, 5)]);
    assert_eq!((moves(&said), folds(&said)), (vec![(3, 5)], vec![(6, 5)]));
}

/// A replayed copy gets another number each time, which nobody sees.
#[test]
fn a_fold_that_only_leads_the_way_is_kept_once() {
    let (mut facts, mut given) = (Facts::default(), Given::new());
    let replay = |number: i64, kept: i64| {
        let mut fold = fold(number, kept);
        fold["dropped_id"] = json!("x");
        json!({ "renumbered": [moved("x", 3, number)], "deduplicated": [fold] })
    };
    for (number, kept) in [(6, 5), (7, 5), (8, 4)] {
        facts.add(&replay(number, kept), &mut given);
    }
    assert_eq!(facts.0.folds.len(), 1, "{facts:?}");
    let store = holds(&[("own", 3), ("x4", 4)]);
    assert_eq!(moves(&store.say(&facts)), [(3, 4)]);
    // One that has to be named leads the way as well.
    facts.add(
        &json!({ "deduplicated": [replay(9, 4)["deduplicated"][0]] }),
        &mut given,
    );
    facts.add(&replay(10, 4), &mut given);
    assert_eq!(facts.0.folds.len(), 1, "{facts:?}");
    assert_eq!(folds(&store.say(&facts)), [(9, 4)]);
}

#[test]
fn a_note_is_named_by_its_first_words_where_it_is_now() {
    let store = Store {
        notes: &[("n", 5), ("own", 3)],
        ..holds(&[])
    };
    let said = store.after(&[
        json!({ "notes_renumbered": [{"id": "n", "from": 3, "to": 4, "text": "old"}] }),
        json!({ "notes_renumbered": [moved("gone", 1, 6), moved("own", 3, 3)] }),
    ]);
    let line = json!({ "id": "n", "from": 3, "to": 5, "text": "note n" });
    assert_eq!(said.notes, [line]);
}

/// A changed number is never dropped because the store could not be asked.
#[test]
fn a_store_that_cannot_answer_leaves_the_numbers_without_a_name() {
    let store = Store {
        answers: false,
        ..holds(&[])
    };
    let said = store.after(&[renumbered("x4", 3, 4), folded(9, 7)]);
    assert_eq!(said.tasks, [moved("x4", 3, 4)]);
    assert_eq!(folds(&said), [(9, 7)]);
}

/// Another program can have written the state file.
#[test]
fn an_entry_that_names_nothing_is_not_read() {
    let odd = json!({ "renumbered": [5, {"from": 1}, moved("x2", 1, 2)], "deduplicated": "no" });
    assert_eq!(Facts::read(&odd).0.tasks, [moved("x2", 1, 2)]);
    assert_eq!(Facts::read(&odd).0.len(), 1);
}
