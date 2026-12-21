//! The default project: who sets it, who inherits it, and the repair on open of
//! one that points nowhere (D21 to D23).

use crate::common::engine;
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

// ---- A1: default-project inheritance ----------------------------------------

#[test]
fn init_sets_default_project_and_task_add_inherits() {
    let e = engine();
    let created = e.project_create(&json!({ "name": "work.x" })).unwrap();
    assert_eq!(created["default"], true);
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work.x"));

    // A bare add inherits the default.
    let added = e.task_add(&json!({ "title": "inherits" })).unwrap();
    let got = e
        .task_get(&json!({ "ref": added["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["project"], "work.x");

    // An explicit project always wins (and must exist - D23).
    e.project_create(&json!({ "name": "other" })).unwrap();
    let a2 = e
        .task_add(&json!({ "title": "explicit", "project": "other" }))
        .unwrap();
    let g2 = e
        .task_get(&json!({ "ref": a2["short_id"].clone() }))
        .unwrap();
    assert_eq!(g2["project"], "other");

    // Exposed via capabilities.
    let caps = e.capabilities().unwrap();
    assert_eq!(caps["default_project"], "work.x");
}

// ---- D21/D22: the default project is explicitly controlled -------------------

/// The bug the user hit by hand: `init work` then `init prive.klussen` silently
/// moved the default, so a bare `add` landed in the project they had just
/// finished creating rather than the one they were working in.
#[test]
fn project_create_claims_the_default_only_when_none_is_set() {
    let e = engine();

    // First project ever: claims the default (the helpful bit).
    let first = e.project_create(&json!({ "name": "work" })).unwrap();
    assert_eq!(
        first["default"], true,
        "the first project must claim the default"
    );
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));

    // Second project: does NOT steal it, and says so in its own result.
    assert_eq!(first["current_default"], "work");
    let second = e
        .project_create(&json!({ "name": "prive.klussen" }))
        .unwrap();
    assert_eq!(
        second["default"], false,
        "a later project must not steal the default"
    );
    assert_eq!(
        second["current_default"], "work",
        "must report what the default still is, not just that it did not move"
    );
    assert_eq!(
        e.default_project().unwrap().as_deref(),
        Some("work"),
        "default was stolen"
    );

    // The behavior that actually matters: a bare add still lands in `work`.
    let added = e.task_add(&json!({ "title": "a task" })).unwrap();
    assert_eq!(
        added["project"], "work",
        "bare add landed in the wrong project"
    );
}

/// `project.use` is the one explicit way to move the default.
#[test]
fn project_use_switches_the_default_and_reports_the_previous_one() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "prive.klussen" }))
        .unwrap();

    let r = e.project_use(&json!({ "name": "prive.klussen" })).unwrap();
    assert_eq!(r["name"], "prive.klussen");
    assert_eq!(r["default"], true);
    assert_eq!(
        r["previous"], "work",
        "the switch must name what it replaced"
    );
    assert_eq!(
        e.default_project().unwrap().as_deref(),
        Some("prive.klussen")
    );

    let added = e.task_add(&json!({ "title": "klus" })).unwrap();
    assert_eq!(added["project"], "prive.klussen");

    // And back again - `previous` tracks the real prior value, not a guess.
    let back = e.project_use(&json!({ "name": "work" })).unwrap();
    assert_eq!(back["previous"], "prive.klussen");
    assert_eq!(
        e.task_add(&json!({ "title": "werk" })).unwrap()["project"],
        "work"
    );
}

/// THE invariant: every mutation writes its event row in the same transaction.
/// `project.use` is a mutation, so it owes the log an event.
#[test]
fn project_use_records_an_event() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "other" })).unwrap();
    e.project_use(&json!({ "name": "other" })).unwrap();

    let events = e.event_list(&json!({ "limit": 50 })).unwrap();
    let uses: Vec<_> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ev| ev["op"] == "use")
        .collect();
    assert_eq!(
        uses.len(),
        1,
        "expected exactly one `use` event, got {uses:?}"
    );
    assert_eq!(uses[0]["entity"], "project");
    assert_eq!(uses[0]["payload"]["name"], "other");
    assert_eq!(uses[0]["payload"]["previous"], "work");
}

/// Validate at the edge: naming a project that does not exist is an error that
/// names it, not a silent write of a ghost default.
#[test]
fn project_use_rejects_an_unknown_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();

    let err = e.project_use(&json!({ "name": "nope" })).unwrap_err();
    assert_eq!(
        err.code,
        ErrorCode::NotFound,
        "same code project.archive gives"
    );
    assert!(
        err.message.contains("nope"),
        "the error must name it: {}",
        err.message
    );
    // The rejected write changed nothing.
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));

    // "" is still a bad_request: req_str rejects it before any lookup, so
    // `use "$UNSET_VAR"` can never write a ghost default (D13/D18).
    let empty = e.project_use(&json!({ "name": "" })).unwrap_err();
    assert_eq!(empty.code, ErrorCode::BadRequest);
    // D23: a whitespace-only name is no longer special-cased here. `create`
    // rejects such a name, so nothing can hold it, and the lookup answers
    // truthfully: it names no project. `use` refusing a name `init` would
    // accept was the one-way door D21 exists to remove, at a narrower edge.
    let blank = e.project_use(&json!({ "name": "   " })).unwrap_err();
    assert_eq!(blank.code, ErrorCode::NotFound);
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));
}

/// D22: archived means out of rotation, so it cannot be pointed at.
#[test]
fn project_use_rejects_an_archived_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "old" })).unwrap();
    e.project_archive(&json!({ "name": "old" })).unwrap();

    let err = e.project_use(&json!({ "name": "old" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("archived"),
        "must explain why: {}",
        err.message
    );
    assert!(err.message.contains("old"));
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));
}

/// D22, the other half: archiving the *current* default un-points it, and says
/// so out loud rather than leaving a default aimed at a retired project.
#[test]
fn archiving_the_default_project_clears_the_default_and_reports_it() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "side" })).unwrap();
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));

    // Archiving a NON-default project leaves the default alone and says nothing.
    let quiet = e.project_archive(&json!({ "name": "side" })).unwrap();
    assert_eq!(quiet["default_cleared"], false);
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));

    // Archiving the default clears it, visibly.
    let loud = e.project_archive(&json!({ "name": "work" })).unwrap();
    assert_eq!(
        loud["default_cleared"], true,
        "silently keeping a retired default is the bug"
    );
    assert_eq!(e.default_project().unwrap(), None);

    // A bare add is now projectless - the same state a fresh store is in.
    let added = e.task_add(&json!({ "title": "homeless" })).unwrap();
    assert_eq!(added["project"], json!(null));

    // No default => the next create claims it, exactly like a fresh store.
    e.project_create(&json!({ "name": "work2" })).unwrap();
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work2"));
}

/// The invisible-field trap: the default drives where a bare add lands, so every
/// read surface that lists projects must show which one it is.
#[test]
fn project_list_marks_the_default_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "prive.klussen" }))
        .unwrap();

    let listed = e.project_list(&json!({})).unwrap();
    let rows = listed["projects"].as_array().unwrap();
    let default_rows: Vec<_> = rows
        .iter()
        .filter(|p| p["default"] == json!(true))
        .collect();
    assert_eq!(
        default_rows.len(),
        1,
        "exactly one row must be marked default: {rows:?}"
    );
    assert_eq!(default_rows[0]["name"], "work");
    // Every row must carry the field, not just the winner - an absent field and
    // a false one are different things to a machine consumer.
    for p in rows {
        assert!(
            p.get("default")
                .map(serde_json::Value::is_boolean)
                .unwrap_or(false),
            "row missing `default`: {p:?}"
        );
    }

    // It tracks `use`.
    e.project_use(&json!({ "name": "prive.klussen" })).unwrap();
    let listed = e.project_list(&json!({})).unwrap();
    let marked: Vec<_> = listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["default"] == json!(true))
        .map(|p| p["name"].clone())
        .collect();
    assert_eq!(marked, vec![json!("prive.klussen")]);
}

/// The other read surface for the same fact: `task.add` must report the project
/// it chose. "silently lands in prive.klussen" is precisely this field missing.
#[test]
fn task_add_reports_the_project_it_landed_in() {
    let e = engine();
    // No default yet: projectless, and it says so rather than omitting the key.
    let orphan = e.task_add(&json!({ "title": "no project" })).unwrap();
    assert!(
        orphan.get("project").is_some(),
        "the field must always be present"
    );
    assert_eq!(orphan["project"], json!(null));

    e.project_create(&json!({ "name": "work" })).unwrap();
    assert_eq!(
        e.task_add(&json!({ "title": "inherited" })).unwrap()["project"],
        "work"
    );
    // Explicit still wins, and is still reported (and must exist - D23).
    e.project_create(&json!({ "name": "other" })).unwrap();
    let explicit = e
        .task_add(&json!({ "title": "explicit", "project": "other" }))
        .unwrap();
    assert_eq!(explicit["project"], "other");
}

/// `project.use` is reachable through the one dispatch table every surface
/// shares, and is enumerated for feature detection.
#[test]
fn project_use_is_dispatchable_and_advertised() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "other" })).unwrap();

    let r = tasqx_core::dispatch(&e, "project.use", &json!({ "name": "other" })).unwrap();
    assert_eq!(r["name"], "other");
    assert_eq!(e.default_project().unwrap().as_deref(), Some("other"));

    let caps = e.capabilities().unwrap();
    let methods: Vec<&str> = caps["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(
        methods.contains(&"project.use"),
        "project.use must be advertised: {methods:?}"
    );
    assert_eq!(caps["default_project"], "other");
}

// ---- D23: the default and every explicit project name a project you can see --

/// A file-backed store path, unique per call (the legacy-repair test has to
/// close and reopen a store, which an in-memory one cannot survive).
fn temp_db_path(stem: &str) -> String {
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir()
        .join(format!("tasqx-{stem}-{pid}-{nanos}.db"))
        .to_string_lossy()
        .into_owned()
}

/// D23: a store written by OLD code can hold a default pointing at an archived
/// project — the old `create` let the newest project steal the key and the old
/// `archive` did not clear it. No sequence of *new* calls can reach that state,
/// so the legacy row is seeded directly: this must pin the repair, not the
/// writers that already uphold the invariant.
#[test]
fn a_default_left_pointing_at_an_archived_project_by_old_code_is_repaired_on_open() {
    let path = temp_db_path("legacy-default");
    {
        let e = Engine::open(&path).unwrap();
        e.project_create(&json!({ "name": "work" })).unwrap();
        e.project_create(&json!({ "name": "prive" })).unwrap();
        e.project_archive(&json!({ "name": "prive" })).unwrap();
        // Rewind to what the old binary would have left behind: `prive` stole
        // the default on create, and archiving it did not clear the key.
        e.conn()
            .execute(
                "INSERT OR REPLACE INTO config (key, value) VALUES ('default_project', 'prive')",
                [],
            )
            .unwrap();
    }

    // Reopening is the upgrade: the repair runs on the way in.
    let e = Engine::open(&path).unwrap();
    assert_eq!(
        e.default_project().unwrap(),
        None,
        "a default aimed at an archived project must not survive the open"
    );
    assert_eq!(
        e.capabilities().unwrap()["default_project"],
        json!(null),
        "capabilities must agree with the project list, not report a ghost"
    );
    let rows = e
        .project_list(&json!({ "include_archived": true }))
        .unwrap();
    let marked: Vec<_> = rows["projects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["default"] == json!(true))
        .collect();
    assert!(
        marked.is_empty(),
        "no row may claim a default the store does not have: {marked:?}"
    );

    // The behavior that actually bit: a bare add filed into the archived project.
    let added = e.task_add(&json!({ "title": "legacy orphan" })).unwrap();
    assert_eq!(
        added["project"],
        json!(null),
        "bare add landed in an archived project"
    );

    // And the store is not stranded: the next create claims the default again.
    e.project_create(&json!({ "name": "fresh" })).unwrap();
    assert_eq!(e.default_project().unwrap().as_deref(), Some("fresh"));
    let _ = std::fs::remove_file(&path);
}

/// The same repair for the other stale shape: a default naming a project row
/// that is not there at all.
#[test]
fn a_default_naming_a_missing_project_is_repaired_on_open() {
    let path = temp_db_path("ghost-default");
    {
        let e = Engine::open(&path).unwrap();
        e.project_create(&json!({ "name": "work" })).unwrap();
        e.conn()
            .execute(
                "INSERT OR REPLACE INTO config (key, value) VALUES ('default_project', 'vanished')",
                [],
            )
            .unwrap();
    }
    let e = Engine::open(&path).unwrap();
    assert_eq!(e.default_project().unwrap(), None);
    assert_eq!(
        e.task_add(&json!({ "title": "x" })).unwrap()["project"],
        json!(null)
    );
    let _ = std::fs::remove_file(&path);
}

/// A healthy default is left alone by the repair — it must fix the broken shape,
/// not quietly wipe the setting on every open.
#[test]
fn a_live_default_survives_the_open_repair() {
    let path = temp_db_path("live-default");
    {
        let e = Engine::open(&path).unwrap();
        e.project_create(&json!({ "name": "work" })).unwrap();
        e.project_create(&json!({ "name": "prive" })).unwrap();
        e.project_use(&json!({ "name": "prive" })).unwrap();
    }
    let e = Engine::open(&path).unwrap();
    assert_eq!(e.default_project().unwrap().as_deref(), Some("prive"));
    assert_eq!(
        e.task_add(&json!({ "title": "x" })).unwrap()["project"],
        "prive"
    );
    let _ = std::fs::remove_file(&path);
}

/// D23: the create event says whether *this* create claimed the default. Its
/// siblings already record their effect on the key (`use` -> `previous`,
/// `archive` -> `default_cleared`); without this the log cannot answer "where
/// were bare adds landing?" for a store whose default was cleared and re-claimed.
#[test]
fn project_create_records_whether_it_claimed_the_default() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "side" })).unwrap();
    // Cleared by archiving the default, then re-claimed by a later create - the
    // sequence that makes "the first create ever" the wrong guess (D22).
    e.project_archive(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "third" })).unwrap();

    let events = e
        .event_list(&json!({ "limit": 50, "entity": "project" }))
        .unwrap();
    let creates: Vec<_> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ev| ev["op"] == "create")
        .collect();
    assert_eq!(creates.len(), 3);
    let claimed_by = |name: &str| -> serde_json::Value {
        creates
            .iter()
            .find(|ev| ev["payload"]["name"] == name)
            .unwrap_or_else(|| panic!("no create event for {name}"))["payload"]["default"]
            .clone()
    };
    assert_eq!(
        claimed_by("work"),
        json!(true),
        "the first create claimed the default"
    );
    assert_eq!(
        claimed_by("side"),
        json!(false),
        "a create that did not claim it must say so"
    );
    assert_eq!(
        claimed_by("third"),
        json!(true),
        "re-claiming after a clear is a claim too"
    );
}
