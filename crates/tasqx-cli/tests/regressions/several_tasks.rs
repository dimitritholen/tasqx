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
    let cases: [(&[&str], &str, Value); 5] = [
        (
            &["modify", "1", "3", "--priority", "L"],
            "priority",
            json!("L"),
        ),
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
fn a_field_and_a_tag_on_one_task_are_one_step() {
    let store = three("several-one-step");
    let saved = store.ok(&["modify", "2", "-p", "H", "+x", "--json"]);
    let saved: Value = serde_json::from_str(&saved).expect("JSON");
    let task = store.task("2");
    assert_eq!(
        (&saved["set"]["priority"], &saved["tags"]),
        (&json!("H"), &json!(["x"]))
    );
    assert_eq!(saved["_rev"], task["_rev"]);

    store.ok(&["undo"]);
    let task = store.task("2");
    assert_eq!(
        (&task["priority"], &task["tags"]),
        (&json!("M"), &json!([]))
    );
}

#[test]
fn a_stale_revision_refuses_the_tag_too_and_reads_as_for_one_field() {
    let store = three("several-stale");
    let err = |args: &[&str]| String::from_utf8_lossy(&store.run(args).stderr).into_owned();
    let field = err(&["modify", "2", "-p", "H", "--expected-rev", "7"]);
    assert!(field.contains("expected_rev 7"), "{field}");
    assert_eq!(
        err(&["modify", "2", "-p", "H", "+x", "--expected-rev", "7"]),
        field
    );
    assert_eq!(err(&["modify", "2", "+x", "--expected-rev", "7"]), field);
    assert_eq!(store.task("2")["tags"], json!([]));
}

/// The day would be the same for all of them.
#[test]
fn a_date_that_counts_from_today_is_refused_for_several_tasks() {
    let store = three("several-signed");
    for due in ["+1w", "on +1w", "-1d", "+2d 17:00"] {
        let args = ["modify", "1", "3", "--due", due];
        store.refuses(&args, "`tasqx modify 1 3 --due 2");
        let err = String::from_utf8_lossy(&store.run(&args).stderr).into_owned();
        let meant = err.rsplit_once("`tasqx ").expect("a command").1;
        let meant: Vec<_> = meant.trim_end().trim_end_matches('`').split(' ').collect();
        store.ok(&meant);
        assert_eq!(store.task("1")["due"], store.task("3")["due"]);
        assert!(store.task("1")["due"].is_string());
        store.ok(&["undo"]);
    }
    store.ok(&["modify", "1", "3", "--due", "in 3 days"]);
    store.ok(&["modify", "1", "--due", "+1w"]);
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
