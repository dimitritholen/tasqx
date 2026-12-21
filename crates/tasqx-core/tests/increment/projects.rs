//! Projects: listing and archiving them, and the names a project or a task may
//! not use (D23).

use crate::common::engine;
use crate::support::{count, plus_hours};
use serde_json::json;
use tasqx_core::ErrorCode;

#[test]
fn project_list_and_archive() {
    let e = engine();
    e.project_create(&json!({ "name": "p.one", "description": "first" }))
        .unwrap();
    e.project_create(&json!({ "name": "p.two" })).unwrap();

    let listed = e.project_list(&json!({})).unwrap();
    assert_eq!(count(&listed), 2);

    e.project_archive(&json!({ "name": "p.one" })).unwrap();

    // Archived hidden by default.
    let active = e.project_list(&json!({})).unwrap();
    assert_eq!(count(&active), 1);
    assert_eq!(active["projects"][0]["name"], "p.two");

    // include_archived surfaces both.
    let all = e
        .project_list(&json!({ "include_archived": true }))
        .unwrap();
    assert_eq!(count(&all), 2);

    // Archiving a missing project is not_found.
    let err = e.project_archive(&json!({ "name": "nope" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

/// D89: `project.archive` counts the open work it leaves behind and reports it,
/// instead of saying nothing while the tasks stay fully live everywhere else.
///
/// #161: `tasqx archive acme` on a project holding an overdue high-priority
/// task and a second open task printed "your default project is unchanged"
/// and exit 0 — nothing about the two tasks `list`, `agenda` and `report`
/// still show. Only `tasqx projects` (without `--all`) stopped mentioning the
/// project at all, so the one moment a user is thinking about "retire this
/// project" is the one line that stays quiet about what retiring it did NOT
/// do to the work inside it.
#[test]
fn project_archive_reports_the_open_work_it_leaves_behind() {
    let e = engine();
    e.project_create(&json!({ "name": "acme" })).unwrap();

    // Overdue and open.
    e.task_add(&json!({
        "title": "acme open task", "project": "acme",
        "priority": "H", "due": plus_hours(-48),
    }))
    .unwrap();
    // Open, not overdue.
    let second = e
        .task_add(&json!({ "title": "acme second", "project": "acme" }))
        .unwrap();
    // Terminal work must NOT inflate the count: done and cancelled stay work
    // that is finished or abandoned, neither of which is "left behind".
    let done = e
        .task_add(&json!({ "title": "acme done", "project": "acme" }))
        .unwrap();
    e.task_done(&json!({ "ref": done["short_id"].clone() }))
        .unwrap();
    let cancelled = e
        .task_add(&json!({ "title": "acme cancelled", "project": "acme" }))
        .unwrap();
    e.task_cancel(&json!({ "ref": cancelled["short_id"].clone() }))
        .unwrap();

    let result = e.project_archive(&json!({ "name": "acme" })).unwrap();
    assert_eq!(
        result["open_tasks"], 2,
        "two open tasks stay behind, done/cancelled must not count: {result}"
    );
    assert_eq!(
        result["open_overdue"], 1,
        "exactly one of the two open tasks is overdue: {result}"
    );

    // The tasks themselves are genuinely untouched (archiving is a shelf, not
    // a delete) — `second` still reads back exactly as filed.
    let got = e
        .task_get(&json!({ "ref": second["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["status"], "pending");
}

/// D22 in the direction the first cut of it missed: `project.archive` on a
/// project that is ALREADY archived is a `conflict`, not a second `ok`.
///
/// The defect this pins shipped and was found by review: the method ran
/// `UPDATE projects SET archived = 1` without reading the prior value and
/// returned `{"archived": true, "default_cleared": false}` regardless, so the
/// run that retired a project and the fourth run that did nothing at all were
/// byte-identical answers. That is D34's unfalsifiable write, and it landed on
/// the one surface D22 names as the place "where did the default go" is
/// answered: the event log grew an `archive` row per repeat.
///
/// It was also the single counterexample to D22's own sentence — repeated in
/// `tasqx archive --help` and in the user guide — that no verb may name an
/// archived project.
#[test]
fn archiving_an_already_archived_project_is_refused_and_writes_nothing() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "old" })).unwrap();
    e.project_archive(&json!({ "name": "old" })).unwrap();

    let err = e.project_archive(&json!({ "name": "old" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(
        err.message.contains("already archived"),
        "must say the state was already reached, not merely that something is wrong: {}",
        err.message
    );
    assert!(
        err.message.contains("old"),
        "must name the project the caller got wrong: {}",
        err.message
    );
    // The refusal must be distinguishable from the archive that did the work,
    // which is the whole point: `use` on the same project says something else.
    let use_err = e.project_use(&json!({ "name": "old" })).unwrap_err();
    assert_ne!(
        err.message, use_err.message,
        "the two archived-project refusals must say which one happened"
    );

    // Nothing was written: exactly one `archive` event for a project archived
    // once, against the one `create`. Counted rather than asserted on the top
    // row, because the defect appended a row and left the top one identical.
    let events = e
        .event_list(&json!({ "entity": "project", "limit": 100 }))
        .unwrap();
    let ops: Vec<&str> = events["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter(|ev| ev["payload"]["name"] == json!("old"))
        .map(|ev| ev["op"].as_str().expect("op"))
        .collect();
    assert_eq!(
        ops.iter().filter(|o| **o == "archive").count(),
        1,
        "a project archived once must have one archive event, got {ops:?}"
    );

    // And the store still reads the same: still archived, default untouched.
    let all = e
        .project_list(&json!({ "include_archived": true }))
        .unwrap();
    let old_row = all["projects"]
        .as_array()
        .expect("projects array")
        .iter()
        .find(|r| r["name"] == json!("old"))
        .expect("old is still listed by --all");
    assert_eq!(old_row["archived"], json!(true));
    assert_eq!(e.default_project().unwrap().as_deref(), Some("work"));
}

/// D23: a whitespace-only project name is rejected where names are born. It used
/// to be accepted, claim the default, print as a blank row, and then be
/// unreachable by the one verb that selects projects.
#[test]
fn project_create_rejects_a_whitespace_only_name() {
    let e = engine();
    let err = e.project_create(&json!({ "name": "   " })).unwrap_err();
    assert_eq!(
        err.code,
        ErrorCode::BadRequest,
        "D18's rule at the create edge"
    );
    // Nothing was written: no row, and no default claimed.
    assert_eq!(
        e.default_project().unwrap(),
        None,
        "a rejected create must not claim the default"
    );
    assert_eq!(
        count(
            &e.project_list(&json!({ "include_archived": true }))
                .unwrap()
        ),
        0
    );
    // "" is rejected by req_str, as it always was.
    assert_eq!(
        e.project_create(&json!({ "name": "" })).unwrap_err().code,
        ErrorCode::BadRequest
    );
}

/// D23: an explicit `project` is validated exactly like `project.use`'s target.
/// A typo used to file the task into a bucket no project surface lists.
#[test]
fn task_add_rejects_an_unknown_explicit_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();

    let err = e
        .task_add(&json!({ "title": "ghost", "project": "totally-not-a-project" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound, "same code project.use gives");
    assert!(
        err.message.contains("totally-not-a-project"),
        "must name it: {}",
        err.message
    );
    // The rejected add wrote nothing at all.
    assert_eq!(
        count(&e.task_list(&json!({})).unwrap()),
        0,
        "a rejected add must not write"
    );
}

/// D23 / D22's other half: an archived project cannot take new tasks, exactly as
/// it cannot be the default. `use <archived>` was a conflict while
/// `add --project <archived>` sailed through with exit 0.
#[test]
fn task_add_rejects_an_archived_explicit_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "prive.klussen" }))
        .unwrap();
    e.project_archive(&json!({ "name": "prive.klussen" }))
        .unwrap();

    let err = e
        .task_add(&json!({ "title": "into archived", "project": "prive.klussen" }))
        .unwrap_err();
    assert_eq!(
        err.code,
        ErrorCode::Conflict,
        "same code project.use gives for an archived one"
    );
    assert!(
        err.message.contains("archived"),
        "must explain why: {}",
        err.message
    );
    assert!(err.message.contains("prive.klussen"));
    assert_eq!(count(&e.task_list(&json!({})).unwrap()), 0);

    // A live project still works, and the default path is untouched.
    assert_eq!(
        e.task_add(&json!({ "title": "ok", "project": "work" }))
            .unwrap()["project"],
        "work"
    );
}

/// The sibling path: `task.modify` moves a task between projects, so it owes the
/// same guard. Half-applying it is how the dependency-reader bug worked.
#[test]
fn task_modify_rejects_an_unknown_or_archived_project() {
    let e = engine();
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.project_create(&json!({ "name": "old" })).unwrap();
    e.project_archive(&json!({ "name": "old" })).unwrap();
    let t = e
        .task_add(&json!({ "title": "x", "project": "work" }))
        .unwrap();
    let r = t["short_id"].clone();

    let ghost = e
        .task_modify(&json!({ "ref": r, "set": { "project": "nope" } }))
        .unwrap_err();
    assert_eq!(ghost.code, ErrorCode::NotFound);
    let archived = e
        .task_modify(&json!({ "ref": r, "set": { "project": "old" } }))
        .unwrap_err();
    assert_eq!(archived.code, ErrorCode::Conflict);

    // Neither rejected modify moved the task or bumped its rev.
    let got = e.task_get(&json!({ "ref": r })).unwrap();
    assert_eq!(got["project"], "work");
    assert_eq!(got["_rev"], 1);

    // Clearing the project is still allowed - null is not a project name.
    e.task_modify(&json!({ "ref": r, "set": { "project": null } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": r })).unwrap()["project"],
        json!(null)
    );
}
