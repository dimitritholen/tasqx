//! An explicitly supplied empty or blank string is a value, and every door gives
//! it the same answer (D35, D36).

use crate::common::engine;
use crate::support::count;
use serde_json::json;
use tasqx_core::ErrorCode;

// ---- D35: an explicitly-supplied empty string is a PRESENT value ------------

/// The read half of D35, on a closed vocabulary. `entity: ""` used to reach
/// `opt_str`, which collapsed it to `None`, so the scoped query became the
/// UNSCOPED one and the caller who asked for a narrow slice got the whole log
/// at `ok: true` — while `entity: "tsak"` one character away was correctly
/// refused. The malformed value got feedback and the empty one did not.
#[test]
fn event_list_refuses_an_explicitly_empty_entity_instead_of_listing_everything() {
    let e = engine();
    e.task_add(&json!({ "title": "t" })).unwrap();
    let err = e
        .event_list(&json!({ "entity": "" }))
        .expect_err("`entity: \"\"` states a scope; it must not widen to the whole log");
    assert_eq!(err.code, ErrorCode::BadRequest);
    for ent in tasqx_core::Entity::ALL {
        assert!(
            err.message.contains(ent.as_str()),
            "must name the way out: {}",
            err.message
        );
    }
}

/// The read half again, on the other closed vocabulary. `group_by: ""` silently
/// grouped by `project` — the default — while `group_by: "bogus"` was refused.
#[test]
fn report_summary_refuses_an_explicitly_empty_group_by_instead_of_defaulting() {
    let e = engine();
    let err = e
        .report_summary(&json!({ "group_by": "" }))
        .expect_err("`group_by: \"\"` must not silently mean the default axis");
    assert_eq!(err.code, ErrorCode::BadRequest);
    for axis in tasqx_core::engine::SUMMARY_GROUP_BY {
        assert!(
            err.message.contains(axis),
            "must list the axes: {}",
            err.message
        );
    }
}

/// The write half, on `task.add`. Each of these silently WROTE A DEFAULT over a
/// value the caller stated: `project: ""` stored NULL (D18's rule, enforced on
/// `task.modify` since D18 and never on `add`), `due: ""` stored null, and the
/// closed vocabularies stored "none". This is D13 on the engine: a shell
/// variable that expands to nothing must not reach the column.
#[test]
fn task_add_refuses_an_explicitly_empty_optional_string() {
    let e = engine();
    for field in [
        "project",
        "priority",
        "due",
        "scheduled",
        "wait",
        "estimate",
        "recurrence",
        "remind",
    ] {
        let err = e
            .task_add(&json!({ "title": "t", field: "" }))
            .expect_err("an explicitly empty value must be refused, not replaced by a default");
        assert_eq!(err.code, ErrorCode::BadRequest, "for {field}");
    }
    assert_eq!(
        count(&e.task_list(&json!({})).unwrap()),
        0,
        "no task may have been written"
    );
}

/// The write half, on `store.import` — the surface D16/D28 hold to every
/// invariant the API enforces. Each pair here had the malformed value refused
/// and the empty one silently accepted as a default.
#[test]
fn store_import_refuses_an_explicitly_empty_field() {
    for (field, value) in [
        ("title", ""),
        ("status", ""),
        ("priority", ""),
        ("project", ""),
        ("due", ""),
        ("estimate", ""),
        ("recurrence", ""),
        ("remind", ""),
    ] {
        let e = engine();
        let mut task =
            json!({ "id": "019f6a0f-99df-7000-8000-0000000000a1", "short_id": 1, "title": "t" });
        task[field] = json!(value);
        let err = e
            .store_import(&json!({ "tasks": [task] }))
            .expect_err("an explicitly empty field must be refused, not written as a default");
        assert_eq!(err.code, ErrorCode::BadRequest, "for {field}");
        assert!(
            err.message.contains(field),
            "must name the field {field}: {}",
            err.message
        );
        assert_eq!(
            e.task_list(&json!({})).unwrap()["count"],
            0,
            "nothing written for {field}"
        );
    }
}

/// An annotation IS its body, so an empty one is a fabricated row — the same
/// thing `a_non_object_annotation_entry_is_rejected_rather_than_minting_a_blank_one`
/// refuses one shape over.
#[test]
fn store_import_refuses_an_empty_annotation_body_or_id() {
    for ann in [json!({ "body": "" }), json!({ "id": "", "body": "note" })] {
        let e = engine();
        let err = e
            .store_import(&json!({ "tasks": [
                { "id": "019f6a0f-99df-7000-8000-0000000000a2", "short_id": 1, "title": "t",
                  "annotations": [ann] }
            ] }))
            .expect_err("an empty annotation field must be refused, not defaulted");
        assert_eq!(err.code, ErrorCode::BadRequest);
        assert_eq!(e.task_list(&json!({})).unwrap()["count"], 0);
    }
}

/// D18's rule at the one edge that still had no parser in front of it: a
/// nullable free-text column. `init x --description "$UNSET"` used to store
/// NULL, giving "no description" two spellings, one of them the caller's
/// stated intent thrown away.
#[test]
fn project_create_refuses_an_explicitly_empty_description() {
    let e = engine();
    let err = e
        .project_create(&json!({ "name": "work", "description": "" }))
        .expect_err("`description: \"\"` must not be laundered into NULL");
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("description"),
        "name the field: {}",
        err.message
    );
}

/// The ONE recorded exception, pinned so it is not "fixed" later. D27 decided
/// that the empty filter matches everything — no filter means no filtering —
/// and the CLI sends exactly this on every unfiltered read, so `filter: ""` is
/// a genuine empty value, not an absent one that happens to agree.
#[test]
fn an_empty_filter_string_is_a_genuine_empty_filter_not_a_refusal() {
    let e = engine();
    e.task_add(&json!({ "title": "one" })).unwrap();
    e.task_add(&json!({ "title": "two" })).unwrap();
    assert_eq!(
        e.task_list(&json!({ "filter": "" })).unwrap(),
        e.task_list(&json!({})).unwrap(),
        "the empty filter must still mean no filtering (D27)"
    );
    assert_eq!(count(&e.task_list(&json!({ "filter": "" })).unwrap()), 2);
    assert_eq!(
        e.store_export(&json!({ "filter": "" })).unwrap()["tasks"],
        e.store_export(&json!({})).unwrap()["tasks"],
    );
    assert_eq!(
        e.report_summary(&json!({ "filter": "" })).unwrap()["groups"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

// ---- D36: one rule for a required string, at every door ----------------------

/// Every door that WRITES a required string must give the same answer to the
/// same blank input. The regression this pins: `task.modify` accepted a title
/// `task.add` and `store.import` refuse, so the API could mint a store that
/// exported cleanly and then failed its own import — D12's round trip broken
/// from inside. The whitespace half is the same bug one character over, and it
/// was already ruled on for a project name in D23.
///
/// The table is deliberately a cross product: the previous rounds shipped three
/// regressions whose single cause was a test that covered one spelling and not
/// its sibling, so neither the doors nor the spellings may be sampled.
#[test]
fn a_blank_required_string_is_refused_at_every_door() {
    // "" is the shape `--title "$UNSET"` produces; the rest are what a shell
    // hands over when the variable expands to padding rather than nothing.
    for blank in ["", " ", "   ", "\t", "\n", " \t \n "] {
        let e = engine();
        let seed = e.task_add(&json!({ "title": "seed" })).unwrap();
        let r#ref = seed["short_id"].clone();

        let add = e.task_add(&json!({ "title": blank })).unwrap_err();
        assert_eq!(
            add.code,
            ErrorCode::BadRequest,
            "task.add must refuse {blank:?}"
        );

        let modify = e
            .task_modify(&json!({ "ref": r#ref, "set": { "title": blank } }))
            .unwrap_err();
        assert_eq!(
            modify.code,
            ErrorCode::BadRequest,
            "task.modify must refuse {blank:?}"
        );

        let project = e.project_create(&json!({ "name": blank })).unwrap_err();
        assert_eq!(
            project.code,
            ErrorCode::BadRequest,
            "project.create must refuse {blank:?}"
        );

        let import = e
            .store_import(&json!({ "tasks": [{
                "id": "019f7eb6-0000-7000-8000-000000000001", "short_id": 9, "title": blank,
            }] }))
            .unwrap_err();
        assert_eq!(
            import.code,
            ErrorCode::BadRequest,
            "store.import must refuse {blank:?}"
        );

        // A refusal writes nothing: the seed keeps its title and its _rev.
        let got = e.task_get(&json!({ "ref": r#ref })).unwrap();
        assert_eq!(
            got["title"], "seed",
            "a refused modify must not have written"
        );
        assert_eq!(
            got["_rev"], 1,
            "a refused modify must not bump the revision"
        );
        assert_eq!(
            count(&e.task_list(&json!({})).unwrap()),
            1,
            "no blank task was created"
        );
    }
}

/// The N2a round trip, end to end through the core: anything the tool accepts
/// must survive export and re-import. Before the fix, `set: {title: ""}` was
/// `ok` and the resulting export was rejected by `store.import` naming the
/// task's uuid — a store you could write and could not restore.
#[test]
fn anything_modify_accepts_can_be_re_imported() {
    let e = engine();
    let seed = e.task_add(&json!({ "title": "alpha" })).unwrap();
    assert!(e
        .task_modify(&json!({ "ref": seed["short_id"].clone(), "set": { "title": "" } }))
        .is_err());

    // And the accepted spelling still round-trips, so the guard above is not
    // just "modify always fails".
    e.task_modify(&json!({ "ref": seed["short_id"].clone(), "set": { "title": "beta" } }))
        .unwrap();
    let exported = e.store_export(&json!({})).unwrap();
    let fresh = engine();
    fresh
        .store_import(&json!({ "tasks": exported["tasks"].clone() }))
        .unwrap();
    assert_eq!(
        fresh.store_export(&json!({})).unwrap()["tasks"],
        exported["tasks"],
        "D12: the unfiltered round trip is byte-identical"
    );
}

/// D28: the strictness belongs at the WRITE door. A store already holding a
/// blank or padded title — written by an older binary, or by another tool —
/// must still export, because refusing to read is how you lose the data the
/// rule was meant to protect. Seeded through the connection because no sequence
/// of current calls can reach that state any more.
#[test]
fn a_store_already_holding_a_blank_title_still_reads_and_exports() {
    for stored in ["", "   ", "  padded  "] {
        let e = engine();
        e.task_add(&json!({ "title": "seed" })).unwrap();
        e.conn()
            .execute("UPDATE tasks SET title = ?1", [stored])
            .unwrap();

        let listed = e.task_list(&json!({})).unwrap();
        assert_eq!(
            count(&listed),
            1,
            "a blank title must not vanish from a read"
        );
        assert_eq!(
            listed["tasks"][0]["title"], stored,
            "and it reads back verbatim"
        );

        let exported = e.store_export(&json!({})).unwrap();
        assert_eq!(
            exported["tasks"][0]["title"], stored,
            "export never refuses (D28)"
        );

        // The other half of D28's asymmetry, and the same shape the rescue
        // export already has for an unrecognized status: that export is refused
        // on the way back IN, loudly and naming the task, because import is a
        // write door. The data is never trapped — it exported, so the user can
        // see the blank title and fix it — but it is not laundered into a fresh
        // store either. A padded title is a legal value and re-imports cleanly.
        let fresh = engine();
        let back = fresh.store_import(&json!({ "tasks": exported["tasks"].clone() }));
        if stored.trim().is_empty() {
            let err = back.unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::BadRequest,
                "a blank title is refused at the door"
            );
            assert!(
                err.message.contains("title"),
                "and the message names what to edit: {}",
                err.message
            );
        } else {
            back.unwrap();
            assert_eq!(
                fresh.store_export(&json!({})).unwrap()["tasks"],
                exported["tasks"],
                "D12: a padded title survives the round trip byte-identical"
            );
        }
    }
}

/// The accepted-value half of the rule, stated so it is a decision and not a
/// side effect: a title with surrounding whitespace is STORED VERBATIM. Trim is
/// the emptiness test, never a normalisation — trimming on write would make
/// `store.import` rewrite the titles of a store that already holds padded rows,
/// and D12's byte-identical round trip would fail on exactly the legacy data
/// D28 says must survive.
#[test]
fn an_accepted_required_string_is_stored_verbatim_not_trimmed() {
    let e = engine();
    let added = e.task_add(&json!({ "title": "  padded  " })).unwrap();
    let r#ref = added["short_id"].clone();
    assert_eq!(
        e.task_get(&json!({ "ref": r#ref.clone() })).unwrap()["title"],
        "  padded  "
    );

    e.task_modify(&json!({ "ref": r#ref.clone(), "set": { "title": "\tmodified " } }))
        .unwrap();
    assert_eq!(
        e.task_get(&json!({ "ref": r#ref })).unwrap()["title"],
        "\tmodified "
    );

    let p = e.project_create(&json!({ "name": " spaced " })).unwrap();
    assert_eq!(
        p["name"], " spaced ",
        "a project name is not trimmed either"
    );

    // The whole point of not trimming: a padded row survives import unchanged.
    let exported = e.store_export(&json!({})).unwrap();
    let fresh = engine();
    fresh
        .store_import(&json!({ "tasks": exported["tasks"].clone() }))
        .unwrap();
    assert_eq!(
        fresh.store_export(&json!({})).unwrap()["tasks"],
        exported["tasks"]
    );
}

/// D36 stops at the write door, and this is where it stops. A store written
/// before D23 can hold a project whose name is whitespace; `project.use` and
/// `project.archive` are LOOKUPS, so they must keep taking the exact string
/// that names it. Applying the write rule there would make that project
/// impossible to select and impossible to retire — D21's one-way door rebuilt
/// by the check meant to prevent it, and D28's "a reader never refuses".
#[test]
fn a_lookup_door_still_accepts_a_name_no_write_door_would_mint() {
    let e = engine();
    // Seeded through the connection because `project.create` refuses it now —
    // which is the whole point: the state is legacy, and it must stay reachable.
    e.project_create(&json!({ "name": "work" })).unwrap();
    e.conn()
        .execute(
            "INSERT INTO projects (id, name, archived, created) \
             VALUES ('p-legacy', '   ', 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

    // Selectable by the exact name it has.
    e.project_use(&json!({ "name": "   " })).unwrap();
    assert_eq!(
        e.default_project().unwrap().as_deref(),
        Some("   "),
        "the legacy project is reachable"
    );
    // And retirable, so there is a way out of it.
    e.project_archive(&json!({ "name": "   " })).unwrap();

    // "" is still refused at a lookup: it is `use "$UNSET"`, and it names nothing.
    assert_eq!(
        e.project_use(&json!({ "name": "" })).unwrap_err().code,
        ErrorCode::BadRequest
    );
    // A whitespace name matching no row is a truthful not_found, not a bad_request.
    assert_eq!(
        e.project_use(&json!({ "name": " \t " })).unwrap_err().code,
        ErrorCode::NotFound,
        "D23: emptiness is checked where names are born, not at the lookup"
    );
}
