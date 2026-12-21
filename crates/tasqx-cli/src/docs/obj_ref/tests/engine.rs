//! What the pages say about the engine, asked of the engine.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use tasqx_core::response_docs::{self as d, FieldDoc};
use tasqx_core::types::Priority;
use tasqx_core::urgency;

use crate::docs::tests::page;

mod lifecycle;

const FAR: &str = "2999-01-01T00:00:00Z";

/// An empty store, and calls into it that say which one failed.
struct Store(tasqx_core::Engine);

impl Store {
    fn new() -> Store {
        Store(tasqx_core::Engine::open_in_memory().expect("an in-memory store"))
    }

    fn call(&self, method: &str, params: Value) -> Value {
        tasqx_core::dispatch(&self.0, method, &params)
            .unwrap_or_else(|e| panic!("{method} {params}: {e}"))
    }

    fn refuses(&self, method: &str, params: Value) {
        let answer = tasqx_core::dispatch(&self.0, method, &params);
        assert!(answer.is_err(), "{method} {params} is not refused");
    }

    /// A new task with these keys beside its title.
    fn add(&self, mut keys: Value) -> i64 {
        keys["title"] = "t".into();
        self.call("task.add", keys)["short_id"]
            .as_i64()
            .expect("a number")
    }

    fn get(&self, id: i64) -> Value {
        self.call("task.get", json!({ "ref": id }))
    }

    fn set(&self, id: i64, set: Value) {
        self.call("task.modify", json!({ "ref": id, "set": set }));
    }

    /// Call `task.<verb>` on `id`, and the status it leaves.
    fn after(&self, verb: &str, id: i64) -> String {
        self.call(&format!("task.{verb}"), json!({ "ref": id }));
        self.status(id)
    }

    fn status(&self, id: i64) -> String {
        self.get(id)["status"]
            .as_str()
            .expect("a status")
            .to_string()
    }
}

/// The `entity` names in backticks are the ones the engine writes and
/// `event.list` accepts.
#[test]
fn documented_event_entities_are_the_engines() {
    let names = |text: &str| -> BTreeSet<String> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    };
    let entities = tasqx_core::types::Entity::ALL.iter();
    let engine: BTreeSet<String> = entities.map(|e| e.as_str().to_string()).collect();
    assert_eq!(names(described(d::EVENT_ROW, "entity")), engine);
    let (_, _, param) = crate::docs::api_ref::param_doc("event.list", "entity");
    assert_eq!(
        names(&param.replace("<code>", "`").replace("</code>", "`")),
        engine
    );
}

fn described(group: &[FieldDoc], key: &str) -> &'static str {
    group.iter().find(|f| f.key == key).expect("a row").desc
}

#[test]
fn a_note_says_how_a_long_body_is_cut() {
    let body = described(d::ANNOTATION_ROW, "body");
    for marker in ["max_body_bytes", "body_truncated", "body_bytes"] {
        assert!(body.contains(marker), "`{marker}` is not named");
    }
    let store = Store::new();
    let id = store.add(json!({}));
    store.call(
        "annotation.add",
        json!({ "ref": id, "body": "0123456789abcdef" }),
    );
    let got = store.call("task.get", json!({ "ref": id, "max_body_bytes": 4 }));
    let note = &got["annotations"][0];
    assert_eq!(
        (&note["body_truncated"], &note["body_bytes"]),
        (&true.into(), &16.into())
    );
}

/// Only `pending` and `backlog` swap with a date. `completed` is promised for
/// the methods that set and clear it, not for the whole store.
#[test]
fn a_date_is_said_to_keep_the_other_statuses() {
    for key in ["scheduled", "wait"] {
        let text = described(d::TASK_CORE, key);
        for kept in ["`active`", "`done`", "`cancelled`"] {
            assert!(text.contains(kept), "TASK_CORE.{key}: {kept}");
        }
    }
    let store = Store::new();
    let done = store.add(json!({}));
    store.after("done", done);
    store.set(done, json!({ "wait": FAR }));
    assert_eq!(store.status(done), "done");

    let completed = described(d::TASK_CORE, "completed");
    assert!(
        completed.contains("task.cancel") && !completed.contains("never"),
        "{completed}"
    );
}

const NOW: &str = "2026-09-16T09:00:00Z";

/// One term of the engine's urgency score, `days` from now for due and created.
fn term(name: &str, priority: Option<Priority>, due: Option<f64>, created: f64) -> f64 {
    let now: jiff::Timestamp = NOW.parse().expect("a time");
    let at = |days: f64| {
        let second = now.as_second() + (days * 86_400.0) as i64;
        jiff::Timestamp::from_second(second)
            .expect("a time")
            .to_string()
    };
    let due = due.map(at);
    let parts = urgency::breakdown_at(priority, due.as_deref(), &at(created), now);
    parts
        .into_iter()
        .find(|(k, _)| *k == name)
        .expect("the term")
        .1
}

#[test]
fn the_urgency_formula_on_the_page_is_the_engines() {
    for (name, priority, weight) in urgency::PRIORITY_TERMS {
        assert_eq!(term("priority", priority, None, 0.0), weight);
        assert!(
            page("obj-task").contains(&format!("<code>{name}</code> {weight:.1}")),
            "{name}"
        );
    }
    let due = |days: f64| term("due_proximity", None, Some(days), 0.0);
    let ramp = urgency::DUE_RAMP_DAYS;
    assert_eq!(
        (due(-1.0), due(0.0)),
        (urgency::DUE_WEIGHT, urgency::DUE_WEIGHT)
    );
    assert!((due(ramp / 2.0) - urgency::DUE_WEIGHT / 2.0).abs() < 1e-9);
    assert_eq!(
        (due(ramp + 5.0), term("due_proximity", None, None, 0.0)),
        (0.0, 0.0)
    );

    let age = |days: f64| term("age", None, None, -days);
    assert!((age(50.0) - 50.0 * urgency::AGE_PER_DAY).abs() < 1e-9);
    assert_eq!(age(1000.0), urgency::AGE_CAP);
}
