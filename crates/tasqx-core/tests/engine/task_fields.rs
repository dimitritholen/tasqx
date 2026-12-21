//! What a stored task holds after `task.add` and `task.modify`, and the resolved
//! values both answer with (D69).

use crate::common::engine;
use serde_json::{json, Value};

// ---- storage round-trip -----------------------------------------------------

#[test]
fn storage_round_trip() {
    let e = engine();
    // D23: an explicit project must name a live project row.
    e.project_create(&json!({ "name": "work" }))
        .expect("init work");
    let added = e
        .task_add(&json!({ "title": "hello world", "priority": "H", "project": "work" }))
        .expect("add");
    let short_id = added["short_id"].as_i64().unwrap();

    let listed = e.task_list(&json!({ "filter": "" })).expect("list");
    assert_eq!(listed["count"], 1);
    let t = &listed["tasks"][0];
    assert_eq!(t["short_id"], short_id);
    assert_eq!(t["title"], "hello world");
    assert_eq!(t["status"], "pending");
    assert_eq!(t["priority"], "H");
    assert_eq!(t["project"], "work");
}

/// #191: `task.add`'s result carried `id`/`short_id`/`status`/`project`/
/// `urgency`/`recurrence` and nothing else, so a caller had no way to verify
/// what the CLI's inline sugar scanner had actually done to the title it sent
/// — `add "Explain what due:friday means in the filter DSL"` silently ate the
/// word `due:friday` and invented a `due` date, and the `--json` result
/// looked identical to one where nothing had been touched. `title`, `due` and
/// `tags` are additive (D56 allows a result to grow, closed against a
/// declared shape) and are exactly the three fields inline sugar can mutate
/// or fabricate out of the title text.
#[test]
fn task_add_echoes_the_fields_its_own_title_can_silently_mutate() {
    let e = engine();
    let added = e
        .task_add(&json!({
            "title": "Explain what means in the filter DSL",
            "due": "2026-09-11T00:00:00Z",
            "tags": ["release"],
        }))
        .unwrap();
    assert_eq!(added["title"], "Explain what means in the filter DSL");
    assert_eq!(added["due"], "2026-09-11T00:00:00Z");
    assert_eq!(added["tags"], json!(["release"]));

    // The two optional fields are present-and-null/empty, not absent, when
    // nothing set them — the same "present" contract `task.get` already
    // gives, so a caller does not have to branch on key-existence.
    let bare = e.task_add(&json!({ "title": "bare" })).unwrap();
    assert_eq!(bare["title"], "bare");
    assert_eq!(bare["due"], Value::Null);
    assert_eq!(bare["tags"], json!([]));
}

// ---- tasqx audit #174 (D69 gap): resolved-value echo on add/modify ---------

/// `task.modify` used to answer only `{short_id, _rev}` — nothing said what
/// the ambiguous text the caller sent (`due:"tomorrow"`, `estimate:"90m"`)
/// actually resolved to, so verifying a write cost a second `task.get` round
/// trip. The result must now carry a `set` map of the RESOLVED values it
/// stored, not the raw strings the caller sent.
#[test]
fn task_modify_echoes_the_resolved_values_it_wrote() {
    let e = engine();
    let sid = e.task_add(&json!({ "title": "t" })).unwrap()["short_id"].clone();

    let result = e
        .task_modify(&json!({
            "ref": sid,
            "set": { "due": "tomorrow", "estimate": "90m" },
        }))
        .unwrap();

    // Untouched by this fix: the pre-existing keys must still be there.
    assert_eq!(result["short_id"], sid);
    assert_eq!(result["_rev"], 2);

    let set = &result["set"];
    // `estimate` deterministically resolves to ISO-8601, so the resolved form
    // is checkable byte-for-byte regardless of when the test runs.
    assert_eq!(
        set["estimate"], "PT90M",
        "estimate must be echoed as the resolved ISO-8601 duration, not the raw \"90m\": {result}"
    );
    // `due` is relative to wall-clock `now`, so pin down only what a caller
    // could not have predicted from the raw text: it is a resolved instant,
    // not the literal word sent.
    let due = set["due"].as_str().expect("due must be a resolved string");
    assert_ne!(
        due, "tomorrow",
        "the caller's raw text must not be echoed back verbatim: {result}"
    );
    assert!(
        due.contains('T') && due.ends_with('Z'),
        "due must be an RFC3339 instant: {due}"
    );

    // Only the fields this call actually named appear in `set` — it is not a
    // dump of the whole task.
    assert_eq!(
        set.as_object().unwrap().len(),
        2,
        "set must carry exactly the fields this call wrote: {result}"
    );
}

/// `task.add`'s result named `status` but never the `scheduled` value that
/// decided it — `status: "backlog"` with no way to check what the ambiguous
/// date behind it actually parsed to. Additive per D56, the same move D85
/// already made for `due`.
#[test]
fn task_add_echoes_the_resolved_scheduled_value() {
    let e = engine();
    let result = e
        .task_add(&json!({ "title": "date echo probe", "scheduled": "2999-01-01T00:00:00Z" }))
        .unwrap();

    assert_eq!(result["status"], "backlog");
    assert_eq!(
        result["scheduled"], "2999-01-01T00:00:00Z",
        "task.add must echo the resolved scheduled it stored: {result}"
    );
}
