//! The drift guard: every field `task.get` returns is in the view, or on the list of
//! fields left out with the reason.

use crate::iso_opts;
use serde_json::{json, Value};
use tasqx_core::markdown::task_detail;
use tasqx_core::{dispatch, Engine};

/// Keys `task_detail` deliberately does not render, each with its reason.
/// Adding to this list is a decision; leaving a key off it and out of the view
/// is the accident this test exists to prevent.
const OMITTED: &[(&str, &str)] = &[
    ("id", "the UUID; short_id is the handle users type"),
    (
        "unmet_blockers",
        "a narrowing of `depends_on` to the unresolved ones, added for `tasqx why` \
         (audit-2026-09 #8); the card already shows the full list via `depends_on` \
         and the `blocked` flag",
    ),
    (
        "delivered_annotation_id",
        "D165's pin, for the card's Delivered row; the detail view prints the whole \
         history, where the pinned note already sits",
    ),
    (
        "first_annotation",
        "D165: a copy of the oldest note for the card, read apart from the page; the \
         detail view's history already carries it when the page reaches back that far",
    ),
    (
        "delivered_annotation",
        "D165: a copy of the delivery note for the card; the detail view's history \
         already carries it",
    ),
];

/// How one key proves it reached the view.
///
/// There is no fallback arm and no generated needle: a key absent from
/// [`RENDERED_AS`] and from [`OMITTED`] fails the guard by name. A fallback that
/// guessed `| {key} |` would have been the substring search this mapping exists
/// to replace — it matches the row's LABEL, which `row()` writes from a literal,
/// so it stays true after the VALUE stops arriving.
enum Shows {
    /// The key renders as its own `| label | value |` row. The needle is built
    /// from the declared label and the task's OWN value, so a row that kept its
    /// label and lost its cell fails. The value is read per snapshot: a key that
    /// is null everywhere yields no needle at all and is reported unaccounted,
    /// which is the right answer — the fixture must populate it or declare it.
    Row(&'static str),
    /// The key does not render as one labelled row — it is folded into another
    /// cell, shares a heading, or lands in a section table. The literal needle
    /// carries the fixture's value wherever the shape allows.
    Cell(&'static str),
}

/// Every key `task.get` returns, and what proves it reached the view.
///
/// This is a declared key-to-row mapping, NOT a substring search for the key
/// name: `_rev` renders as `rev`, `urgency` sits inside the priority cell and
/// `status_unrecognized` turns into a suffix on the status cell, so a text
/// search would miss all three and match by accident on values.
///
/// The needles carry content, not just structure. `short_id` and `title` share
/// one heading, and a needle of `## #` would be satisfied by a heading that had
/// lost the title — a guard that passes on the fault it exists to catch. Every
/// entry here therefore points at a fixture value: literally for [`Shows::Cell`],
/// and through the task's own JSON for [`Shows::Row`].
const RENDERED_AS: &[(&str, Shows)] = &[
    ("short_id", Shows::Cell("## #2 ·")),
    ("title", Shows::Cell("· fully populated")),
    ("status", Shows::Row("status")),
    // The flag is a boolean, and the only trace it leaves is this suffix. A
    // needle of `| status |` would be satisfied by the always-present status
    // row, which is how rule 4 could be deleted outright with this guard still
    // green.
    (
        "status_unrecognized",
        Shows::Cell("| status | Done (unrecognized — "),
    ),
    ("priority", Shows::Cell("| priority | H (urgency 6) |")),
    ("urgency", Shows::Cell("(urgency 6)")),
    ("project", Shows::Row("project")),
    ("tags", Shows::Cell("| tags | a, b |")),
    ("estimate", Shows::Row("estimate")),
    (
        "tracked",
        Shows::Cell("| tracked | PT1H (adjusted +PT1H) |"),
    ),
    ("tracked_adjustment", Shows::Cell("(adjusted +PT1H)")),
    ("due", Shows::Row("due")),
    ("scheduled", Shows::Row("scheduled")),
    ("wait", Shows::Row("wait")),
    ("remind", Shows::Row("remind")),
    ("recurrence", Shows::Row("recurrence")),
    // D170: a suffix on the recurrence cell, naming the predecessor.
    (
        "spawned_from",
        Shows::Cell("| recurrence | weekly on mon from #2 |"),
    ),
    ("active_since", Shows::Row("active since")),
    // D236: the live claim, as two rows.
    ("claimed_by", Shows::Row("claimed by")),
    ("claim_expires", Shows::Row("claim expires")),
    ("completed", Shows::Row("completed")),
    ("blocked", Shows::Cell("| blocked | yes |")),
    ("depends_on", Shows::Cell("| depends on | #1 |")),
    // The reverse edge (tasqx audit #159): task 1 is the blocker of the fixture
    // edge added above, so its OWN `task.get` — not task 2's — is where this
    // ever renders non-empty.
    ("blocks", Shows::Cell("| blocks | #2 |")),
    // D239: its own section, one line a ref.
    (
        "git_refs",
        Shows::Cell("- pr https://github.com/o/r/pull/7 · closed"),
    ),
    // D139: one row for the pair, because a spend with no threshold beside it
    // is a number the reader has nothing to do with, and the buckets below
    // already report the spend.
    (
        "budget_tokens",
        Shows::Cell("| budget | 12 / 1000 fresh tokens |"),
    ),
    (
        "fresh_tokens",
        Shows::Cell("| budget | 12 / 1000 fresh tokens |"),
    ),
    ("over", Shows::Cell("| budget | 12 / 1000 fresh tokens |")),
    // D138: the criterion renders as a checklist line, its state as the marker.
    ("checks", Shows::Cell("- [x] the criterion")),
    ("created", Shows::Row("created")),
    ("modified", Shows::Row("modified")),
    ("_rev", Shows::Row("rev")),
    // The count is what this view derives from the array. That the BODIES land
    // verbatim is pinned by
    // `annotation_bodies_survive_verbatim_including_their_own_markdown`, which
    // compares the whole output.
    ("annotations", Shows::Cell("### Annotations (1)")),
    // Both only ever show on a PAGED read — a whole history renders exactly as
    // it did before pagination existed, which is the point. The needles carry
    // the paged fixture's own numbers, so a header that kept its shape and lost
    // the total, or a notice that stopped naming the offset that continues the
    // history, fails here rather than passing on structure alone.
    ("annotations_total", Shows::Cell("### Annotations (1 of 3)")),
    // The page's own position. Its needle is the clause that only appears when
    // the offset is non-zero, so a renderer that went back to assuming every
    // page starts at the newest annotation fails here rather than shipping a
    // heading that is false on every page but the first.
    ("annotations_offset", Shows::Cell("after the 1 most recent")),
    (
        "annotations_next_offset",
        Shows::Cell("`annotations_offset: 2`"),
    ),
    // D148's tombstone list. The needle is the line's fixed opening rather than
    // a whole line: both of the values on it — a UUIDv7 id and the instant the
    // scrub happened — are minted at runtime by the fixture below, so a literal
    // carrying them could not be written here. The WHOLE line is pinned
    // byte-for-byte by `a_removed_annotation_prints_its_tombstone_under_the_page`,
    // which builds its result by hand; this entry's job is only to prove the
    // key reaches the view at all.
    ("annotations_removed", Shows::Cell("_(annotation ")),
    (
        "tokens",
        Shows::Cell("| claude-code | 12 | 0 | 0 | 0 | self-report | medium |"),
    ),
];

/// The scalar a `Shows::Row` needle interpolates, or `None` when the snapshot
/// does not carry one. Strings and numbers only: those are the JSON shapes the
/// view writes into a cell unchanged.
fn cell_value(task: &Value, key: &str) -> Option<String> {
    match task.get(key)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[test]
fn every_field_task_get_returns_is_accounted_for_in_the_view() {
    // A task with EVERY field populated, so no key can be missing merely
    // because this fixture left it null.
    //
    // `active_since` and `completed` cannot both hold a value on one task —
    // starting sets the first, completing clears it and sets the second — so
    // the task is read MORE THAN ONCE, and a key counts as accounted for when
    // any snapshot shows it. Rendering one snapshot would otherwise leave
    // whichever field the snapshot cannot hold permanently unchecked.
    let engine = Engine::open_in_memory().expect("engine");
    let d = |m: &str, p: &Value| dispatch(&engine, m, p).expect("dispatch");
    d("project.create", &json!({ "name": "p" }));
    d("task.add", &json!({ "title": "blocker" }));
    d(
        "task.add",
        &json!({
            "title": "fully populated",
            "project": "p", "priority": "H", "tags": ["a", "b"],
            "estimate": "PT3H", "due": "2030-01-01T00:00:00Z",
            // Both in the past: a future `wait`/`scheduled` would land the task
            // in `backlog`, which cannot be started, and this fixture needs an
            // `active_since`.
            "scheduled": "2020-01-02T00:00:00Z", "wait": "2020-01-01T00:00:00Z",
            "remind": "-1h", "recurrence": "weekly on mon",
            // D139's gauge needs a threshold to render at all, and the fixture
            // is the one task here that carries every field.
            "budget_tokens": 1000
        }),
    );
    d("dependency.add", &json!({ "ref": 2, "depends_on": 1 }));
    // The BLOCKER's own read — task 2's snapshots all carry an empty
    // `blocks` (nothing depends on the dependent), so the reverse edge only
    // renders on task 1's side of the same fixture edge.
    // D239: a ref on the blocker, through the inbound door; `closed` only
    // annotates, so task 1's status is the same either way.
    d(
        "git.event",
        &json!({ "event": "closed", "branch": "task/1-x", "pr": "https://github.com/o/r/pull/7" }),
    );
    let blocker = d("task.get", &json!({ "ref": 1 }));
    d("annotation.add", &json!({ "ref": 2, "body": "note" }));
    // D138: marked, so the state's marker and the evidence line are both
    // exercised rather than merely declared.
    let check = d("check.add", &json!({ "ref": 2, "body": "the criterion" }));
    d(
        "check.set",
        &json!({
            "ref": 2, "check_id": check["check"]["id"],
            "state": "passed", "evidence": "proof"
        }),
    );
    d(
        "token.add",
        &json!({
            "ref": 2, "tool": "claude-code", "source": "self-report",
            "confidence": "medium", "input_tokens": 12
        }),
    );

    // `pending` and `backlog` are read too, and that is not padding: an
    // adversarial review found that snapshotting only active/done/anomalous let a
    // key emitted ONLY for a pending task slip past this guard green — and
    // `pending` is the status every task tasqx creates starts in. The probe that
    // proved it (`if status is pending { v["probe"] = ... }` in
    // `flag_unrecognized_status`) passed before this snapshot existed and fails
    // now. `backlog` needs its own task: it is what a future `wait` produces, and
    // a task in it cannot be started, so task 2 can never visit both.
    // D236: claimed by the shell (`user`), so the start below is the
    // holder's own and is allowed.
    d("task.claim", &json!({ "ref": 2 }));
    let pending = d("task.get", &json!({ "ref": 2 }));
    d(
        "task.add",
        &json!({ "title": "waiting", "wait": "2099-01-01T00:00:00Z" }),
    );
    let waiting = d("task.get", &json!({ "ref": 3 }));

    // A PAGED read, because the keys an elided history adds cannot be accounted
    // for by any snapshot that returned its annotations whole: `task.get`
    // answers whole unless asked otherwise, so nothing above can ever carry a
    // next-page offset. The fixture has to ask.
    d("task.add", &json!({ "title": "long history" }));
    for i in 0..3 {
        d(
            "annotation.add",
            &json!({ "ref": 4, "body": format!("note {i}") }),
        );
    }
    // Offset 1, not 0: a page at the newest end leaves `annotations_offset`
    // invisible in the view, and a key whose value never shows is a key this
    // guard cannot account for.
    let elided = d(
        "task.get",
        &json!({ "ref": 4, "annotations_limit": 1, "annotations_offset": 1 }),
    );

    // A SCRUBBED note, on its own task: `annotations_removed` is empty on every
    // snapshot above, and a key whose value is never non-empty is a key this
    // guard cannot account for. Its own task rather than #4's, because removing
    // one of that history's three notes would move the page numbers the two
    // paging needles above carry.
    d("task.add", &json!({ "title": "held a secret" }));
    let leaked = d(
        "annotation.add",
        &json!({ "ref": 5, "body": "sk-super-secret-token" }),
    );
    d(
        "annotation.remove",
        &json!({ "ref": 5, "annotation_id": leaked["annotation"]["id"] }),
    );
    let scrubbed = d("task.get", &json!({ "ref": 5 }));

    d("task.start", &json!({ "ref": 2 }));
    let running = d("task.get", &json!({ "ref": 2 }));
    // `force`: #2 still depends on #1, which this fixture leaves pending on
    // purpose (it is what makes `blocked`/`unmet_blockers` non-empty above),
    // and D150 refuses that completion without the override.
    let done = d("task.done", &json!({ "ref": 2, "force": true }));
    // D166: a correction, so `tracked_adjustment` carries a value to render.
    d(
        "task.adjust_tracked",
        &json!({ "ref": 2, "delta": "+1h", "reason": "forgot to start" }),
    );
    let finished = d("task.get", &json!({ "ref": 2 }));
    // #2 recurs, so its completion spawned the next occurrence — the one task
    // here whose `spawned_from` (D170) is not null.
    let spawn = d("task.get", &json!({ "ref": done["spawned"]["short_id"] }));
    // `status_unrecognized` is emitted for a status no writer of THIS build
    // could have produced (D28), so a fixture that only drives the state
    // machine can never carry it — and a mapping that can never fire is a
    // mapping nobody is checking. A store written by a newer build is what
    // produces it in the field; `crates/tasqx-core/tests/increment/support.rs`
    // reaches that state the same way, by writing the status through the connection
    // rather than through the API that refuses it.
    engine
        .conn()
        .execute("UPDATE tasks SET status = 'Done' WHERE short_id = 2", [])
        .expect("a store from a newer build");
    let anomalous = d("task.get", &json!({ "ref": 2 }));

    let snapshots: Vec<(Value, String)> = [
        pending, waiting, elided, scrubbed, running, finished, anomalous, blocker, spawn,
    ]
    .into_iter()
    .map(|task| {
        let view = task_detail(&task, &iso_opts());
        (task, view)
    })
    .collect();

    let mut keys: Vec<String> = Vec::new();
    for (task, _) in &snapshots {
        for key in task.as_object().expect("task.get returns an object").keys() {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }

    let mut unaccounted: Vec<(&str, String)> = Vec::new();
    for key in &keys {
        if OMITTED.iter().any(|(k, _)| k == key) {
            continue;
        }
        let Some((_, shows)) = RENDERED_AS.iter().find(|(k, _)| k == key) else {
            unaccounted.push((key, "not in RENDERED_AS or OMITTED".to_string()));
            continue;
        };
        // A needle per snapshot, checked against THAT snapshot's view: a `Row`
        // needle carries the value the very task being rendered holds, so it
        // cannot be satisfied by a different snapshot's cell.
        let mut needles: Vec<String> = Vec::new();
        let mut found = false;
        for (task, view) in &snapshots {
            let needle = match shows {
                Shows::Cell(literal) => (*literal).to_string(),
                Shows::Row(label) => match cell_value(task, key) {
                    Some(value) => format!("| {label} | {value} |"),
                    None => continue,
                },
            };
            found |= view.contains(&needle);
            if !needles.contains(&needle) {
                needles.push(needle);
            }
        }
        if !found {
            let tried = if needles.is_empty() {
                "no snapshot carried a value to look for".to_string()
            } else {
                format!("looked for {needles:?}")
            };
            unaccounted.push((key, tried));
        }
    }

    let views: Vec<&str> = snapshots.iter().map(|(_, v)| v.as_str()).collect();
    assert!(
        unaccounted.is_empty(),
        "fields task.get returns whose VALUE the detail view neither renders \
         nor declares as omitted: {unaccounted:#?}\n\nAdd each to the view, to \
         RENDERED_AS with the row it lands in, or to OMITTED with a reason.\n\n\
         views were:\n{}",
        views.join("\n----\n")
    );
}
