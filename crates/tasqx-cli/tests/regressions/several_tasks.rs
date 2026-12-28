//! D393: one command on several tasks is one step, for all of them or for none.

use serde_json::{json, Value};

use super::title_safety::Store;

fn three(tag: &'static str) -> Store {
    let store = Store::with_task(tag, "Write the report");
    store.ok(&["add", "Order paper", "-p", "M"]);
    store.ok(&["add", "Call the bank"]);
    store
}

#[test]
fn each_verb_changes_the_named_tasks_and_one_undo_takes_all_back() {
    let store = three("several-verbs");
    for id in ["1", "2", "3"] {
        store.ok(&["tag", id, "old"]);
    }
    let all = |field: &str| ["1", "2", "3"].map(|id| store.task(id)[field].clone());
    let cases: [(&[&str], &str, Value); 4] = [
        (&["tag", "1,3", "+2026"], "tags", json!(["2026", "old"])),
        (&["untag", "1", "3", "old"], "tags", json!([])),
        (&["done", "#1", "3"], "status", json!("done")),
        (&["cancel", "3", "1"], "status", json!("cancelled")),
    ];
    for (args, field, now) in cases {
        let before = all(field);
        let text = store.ok(args);
        assert!(
            text.contains("2 tasks") && text.contains("#3  Call"),
            "{text}"
        );
        assert_eq!(
            all(field),
            [now.clone(), before[1].clone(), now],
            "{args:?}"
        );
        store.ok(&["undo"]);
        assert_eq!(all(field), before, "undo of {args:?}");
    }
}

#[test]
fn one_task_that_refuses_keeps_all_of_them_as_they_were() {
    let store = three("several-none");
    store.ok(&["cancel", "3"]);
    let out = store.run(&["done", "1", "3", "99"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("nothing was changed") && err.contains("#3"),
        "{err}"
    );
    assert!(err.contains("99"), "{err}");
    assert_eq!(store.task("1")["status"], "pending");
}
