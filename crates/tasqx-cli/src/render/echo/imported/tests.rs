//! The import echo and its notes.

use super::*;
use serde_json::{json, Value};

use crate::render::echo::test_support::{plain, unicode};

/// D190/#767: a project description conflict gets its own note, naming both
/// the project and the payload text that was dropped — the same way
/// `renumbered` and `docs_merged` name what changed the caller did not ask
/// for. Dry run prints the identical note; nothing about the wording depends
/// on whether the write actually landed.
#[test]
fn imported_notes_a_dropped_project_description() {
    let ctx = unicode(120);
    for dry_run in [false, true] {
        let out = imported(
            &ctx,
            &json!({
                "imported": 0,
                "projects_imported": 1,
                "docs_imported": 0,
                "dry_run": dry_run,
                "project_description_conflicts": [
                    { "name": "tasqx", "dropped": "B's tasqx description" },
                ],
            }),
        );
        assert!(
            out.contains(
                "project \"tasqx\" kept its description here; the import's was \"B's tasqx description\""
            ),
            "{out}"
        );
    }
}

/// Review finding: a multi-line or otherwise control-byte-carrying dropped
/// description must not tear the note across stray blank lines, nor leak a
/// raw escape byte to the terminal. `s()` (`render.rs`) already runs every
/// echoed free-text field through `san` before this note ever sees it — the
/// same guard a tag name or an annotation body gets — so the newline and tab
/// become plain spaces and the escape byte is dropped outright, the same
/// rule `san`'s own doc comment states.
#[test]
fn imported_flattens_a_multiline_dropped_description_in_its_note() {
    let ctx = unicode(120);
    let out = imported(
        &ctx,
        &json!({
            "imported": 0,
            "projects_imported": 1,
            "docs_imported": 0,
            "project_description_conflicts": [
                { "name": "tasqx", "dropped": "line one\nline two\tline\x1bthree" },
            ],
        }),
    );
    assert!(
        out.contains("line one line two linethree"),
        "the newline and tab must become plain spaces, not vanish or split the note: {out}"
    );
    assert!(!out.contains("line one\nline two"), "{out:?}");
    assert!(
        !out.contains('\x1b'),
        "a raw escape byte must not reach the terminal: {out:?}"
    );
}

/// No conflicts, no note — the field is always present but empty, the same
/// rule `renumbered` follows.
#[test]
fn imported_is_silent_with_no_project_description_conflicts() {
    let ctx = unicode(120);
    let out = imported(
        &ctx,
        &json!({
            "imported": 0,
            "projects_imported": 1,
            "docs_imported": 0,
            "project_description_conflicts": [],
        }),
    );
    assert!(!out.contains("kept its description"), "{out}");
}

/// D189: a merged task's note names each field that differed and the side it
/// came from, and how far tracked time moved — never "took the payload copy"
/// for a merge that kept half the store's row.
#[test]
fn a_merged_task_names_its_fields_and_the_tracked_time_it_gained() {
    let ctx = unicode(200);
    let line = |entry: Value| imported(&ctx, &json!({ "imported": 1, "merged": [entry] }));
    let mixed = line(json!({
        "id": "T", "took": "mixed", "from_store": ["status", "completed"],
        "from_payload": ["title"], "tracked_delta_seconds": 1200,
    }));
    assert!(
        mixed.contains(
            "merged: task T took status, completed from the store and title from the \
             payload; tracked +20m from the payload"
        ),
        "{mixed}"
    );
    let only_time = line(json!({
        "id": "T", "took": "store", "from_store": [], "from_payload": [],
        "tracked_delta_seconds": 600,
    }));
    assert!(
        only_time.contains("merged: task T: tracked +10m from the payload"),
        "{only_time}"
    );
    let nothing = line(json!({
        "id": "T", "took": "store", "from_store": [], "from_payload": [],
        "tracked_delta_seconds": 0,
    }));
    assert!(
        nothing.contains("merged: task T took the store copy"),
        "{nothing}"
    );
}

/// D191: a recurrence occurrence folded into an older copy of itself is a
/// deletion the caller did not ask for, so each fold is named, with both
/// numbers; a dropped copy that had already moved on says where the survivor
/// now stands, and an edge dropped to avoid a cycle is named.
#[test]
fn imported_names_every_folded_occurrence() {
    let ctx = plain(200);
    let out = imported(
        &ctx,
        &json!({
            "imported": 2,
            "deduplicated": [
                { "kept": 7, "dropped": 9, "spawned_from": 3, "dropped_status": "pending",
                  "status": "pending", "dropped_dependencies": [] },
                { "kept": 8, "dropped": 10, "spawned_from": null, "dropped_status": "done",
                  "status": "done", "dropped_dependencies": [4, 5] },
                { "kept": 11, "dropped": 12, "dropped_dependencies": [null] },
                { "kept": 13, "dropped": 14, "dropped_dependencies": [null, 4] },
            ],
        }),
    );
    assert!(
        out.contains("note: occurrence #9 duplicated #7 (both spawned from #3); kept #7\n"),
        "{out}"
    );
    assert!(
        out.contains(
            "note: occurrence #10 duplicated #8 (both spawned from the same task); kept #8; \
             #10 was done, #8 is now done; dropped its dependency on #4, #5 (it would close a \
             cycle)\n"
        ),
        "{out}"
    );
    for says in [
        "kept #11; dropped a dependency (it would close a cycle)\n",
        "kept #13; dropped its dependency on #4, another task (it would close a cycle)\n",
    ] {
        assert!(out.contains(says), "{says} not in {out}");
    }
}

/// Task #251: a note's number may be all somebody wrote down, so a note that
/// took another one is named, by its first words, or by its id when the
/// answer is an older daemon's and holds none.
#[test]
fn imported_names_every_renumbered_note() {
    let of = |moved: Value| {
        let result = json!({ "imported": 0, "notes_renumbered": [moved] });
        imported(&plain(200), &result)
    };
    let named = of(json!({"id": "N", "from": 3, "to": 5, "text": "Buy\u{1b}[31m milk"}));
    let says = "note: renumbered: note #3 is taken here, so note \"Buy[31m milk\" is now note #5\n";
    assert!(named.ends_with(says), "{named}");
    let bare = of(json!({"id": "N", "from": 3, "to": 5}));
    assert!(bare.contains("so note N is now note #5"), "{bare}");
}

/// D355: the task that had #2 went into the one that wanted it, so #2 is free.
#[test]
fn a_number_whose_task_was_folded_away_was_taken_and_is_not() {
    let result = json!({
        "imported": 1,
        "renumbered": [{"id": "A", "from": 2, "to": 3}, {"id": "B", "from": 1, "to": 4}],
        "deduplicated": [{"dropped": 2, "kept": 3, "spawned_from": 1}],
    });
    let out = imported(&plain(200), &result);
    assert!(
        out.contains("#2 was taken here, so task A is now #3"),
        "{out}"
    );
    assert!(
        out.contains("#1 is taken here, so task B is now #4"),
        "{out}"
    );
}
