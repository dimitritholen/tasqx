//! The numbers of one sync over more than one merge (D355). A task here is
//! named by its number, so `x9` is the one that had #9.

use super::*;

/// Every `store.import` answer in `merges`, added in order.
fn after(merges: &[Value]) -> Changed {
    let mut changed = Changed::default();
    merges.iter().for_each(|merge| changed.add(merge));
    changed
}

fn moved(id: &str, from: i64, to: i64) -> Value {
    json!({ "id": id, "from": from, "to": to })
}

fn fold(dropped: i64, kept: i64) -> Value {
    json!({
        "dropped": dropped, "kept": kept, "spawned_from": 1,
        "dropped_id": format!("x{dropped}"), "kept_id": format!("x{kept}"),
        "dropped_status": "pending", "status": "pending", "dropped_dependencies": [],
    })
}

fn folds(changed: &Changed) -> Vec<(i64, i64)> {
    let number = |fold: &Value, key: &str| fold[key].as_i64().unwrap();
    let all = changed.folds.iter();
    all.map(|f| (number(f, "dropped"), number(f, "kept")))
        .collect()
}

#[test]
fn a_number_folded_twice_is_named_once_with_its_last_number() {
    let changed = after(&[
        json!({ "deduplicated": [fold(9, 7)] }),
        json!({ "deduplicated": [fold(7, 4)] }),
    ]);
    assert_eq!(folds(&changed), [(9, 4), (7, 4)]);
    assert_eq!(changed.folds[0]["kept_id"], "x4");
}

/// #6 was given out and taken back inside one sync, so nobody noted it. The
/// number the task had where it came from is the one to explain.
#[test]
fn a_task_renumbered_and_then_folded_is_named_once_from_its_first_number() {
    let renumber = json!({ "renumbered": [moved("x6", 3, 6)] });
    let folded = json!({ "deduplicated": [fold(6, 5)] });
    let one_merge = json!({
        "renumbered": renumber["renumbered"], "deduplicated": folded["deduplicated"],
    });
    for merges in [vec![renumber, folded], vec![one_merge]] {
        let changed = after(&merges);
        assert_eq!(changed.tasks, [moved("x5", 3, 5)]);
        assert_eq!(folds(&changed), []);
    }
}

#[test]
fn a_task_that_is_back_on_its_first_number_is_not_named() {
    let changed = after(&[
        json!({ "renumbered": [moved("x3", 2, 3)] }),
        json!({ "deduplicated": [fold(3, 2)] }),
    ]);
    assert!(changed.is_empty(), "{changed:?}");
}

/// The survivor of the first fold was here before, so when it goes as well
/// its own number needs a word next to the one that led to it.
#[test]
fn a_survivor_that_is_folded_later_is_named_for_its_own_number_too() {
    let changed = after(&[
        json!({ "renumbered": [moved("x6", 3, 6)], "deduplicated": [fold(6, 5)] }),
        json!({ "deduplicated": [fold(5, 4)] }),
    ]);
    assert_eq!(changed.tasks, [moved("x4", 3, 4)]);
    assert_eq!(folds(&changed), [(5, 4)]);
}

/// A second snapshot, or a second attempt, brings the dropped copy back and
/// the merge folds it again.
#[test]
fn a_copy_that_comes_back_and_is_folded_again_is_named_once() {
    let again = json!({ "deduplicated": [fold(9, 7)] });
    assert_eq!(folds(&after(&[again.clone(), again])), [(9, 7)]);
    let again = json!({ "renumbered": [moved("x6", 3, 6)], "deduplicated": [fold(6, 5)] });
    let changed = after(&[again.clone(), again]);
    assert_eq!(changed.tasks, [moved("x5", 3, 5)]);
}

/// The parent both copies were made from can be folded by a later merge.
#[test]
fn the_task_they_were_made_from_is_named_by_the_number_it_has() {
    let mut child = fold(9, 7);
    child["spawned_from"] = json!(3);
    let changed = after(&[
        json!({ "deduplicated": [child] }),
        json!({ "deduplicated": [fold(3, 2)] }),
    ]);
    assert_eq!(changed.folds[0]["spawned_from"], 2);
}

/// Another program can have written the state file.
#[test]
fn an_entry_that_names_nothing_is_not_read() {
    let odd = json!({ "renumbered": [5, {"from": 1}, moved("x2", 1, 2)], "deduplicated": "no" });
    let read = Changed::read(&odd);
    assert_eq!((read.len(), &read.tasks[0]), (1, &moved("x2", 1, 2)));
}
