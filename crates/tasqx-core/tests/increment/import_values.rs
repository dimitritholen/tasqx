//! The values `store.import` refuses: a status, priority, reminder, recurrence,
//! id, date or duration it cannot read.

use crate::common::engine;
use crate::support::count;
use serde_json::{json, Value};
use tasqx_core::ErrorCode;

/// An unparseable `status` used to be written to the row verbatim and then
/// laundered back to `pending` by the row reader — so a `done` task with a
/// mis-cased status came back as open work while still carrying `completed`.
/// Import rejects instead, following the D12 precedent for a bad reference.
#[test]
fn import_rejects_an_unparseable_status_or_priority() {
    let a = engine();
    let t = a.task_add(&json!({ "title": "finished" })).unwrap();
    a.task_done(&json!({ "ref": t["short_id"].clone() }))
        .unwrap();
    let good = a.store_export(&json!({})).unwrap()["tasks"].clone();
    assert_eq!(good[0]["status"], "done", "precondition: exported as done");

    let mut bad = good.clone();
    bad[0]["status"] = json!("Done");
    let b = engine();
    let err = b.store_import(&json!({ "tasks": bad })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("Done"),
        "the message must name the offending value: {}",
        err.message
    );
    assert_eq!(
        count(&b.task_list(&json!({ "all": true })).unwrap()),
        0,
        "a rejected import writes nothing"
    );

    let mut bad = good.clone();
    bad[0]["priority"] = json!("urgent");
    let c = engine();
    let err = c.store_import(&json!({ "tasks": bad })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("urgent"),
        "the message must name the offending value: {}",
        err.message
    );

    // The valid payload still imports, and still comes back done.
    let d = engine();
    d.store_import(&json!({ "tasks": good.clone() })).unwrap();
    assert_eq!(d.store_export(&json!({})).unwrap()["tasks"], good);
}

/// D28's rule in the last two fields it skipped. `remind` and `recurrence` were
/// read straight into the INSERT, so a payload carrying `remind:"sometime"` or
/// `recurrence:"every blue moon"` imported with exit 0 — values `task.add` and
/// `task.modify` reject through these very parsers — and then came back out of
/// the next export verbatim, propagating to every downstream store (D16's
/// concern). Neither field ever schedules anything when unparseable, so the
/// damage is silent: the user asked to be reminded and simply never is.
#[test]
fn import_rejects_an_unparseable_remind_or_recurrence() {
    let seed = || {
        json!([{ "id": "0193bbbb-0000-7000-8000-00000000000b", "short_id": 1,
                 "title": "hostile", "status": "pending" }])
    };

    let mut bad = seed();
    bad[0]["remind"] = json!("sometime");
    let a = engine();
    let err = a.store_import(&json!({ "tasks": bad })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("sometime"),
        "must name the offending value: {}",
        err.message
    );
    assert!(
        err.message.contains("remind"),
        "must name the offending field: {}",
        err.message
    );
    assert_eq!(
        count(&a.task_list(&json!({ "all": true })).unwrap()),
        0,
        "a rejected import writes nothing"
    );

    let mut bad = seed();
    bad[0]["recurrence"] = json!("every blue moon");
    let b = engine();
    let err = b.store_import(&json!({ "tasks": bad })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(
        err.message.contains("every blue moon"),
        "must name the offending value: {}",
        err.message
    );
    assert!(
        err.message.contains("recurrence"),
        "must name the offending field: {}",
        err.message
    );
    assert_eq!(
        count(&b.task_list(&json!({ "all": true })).unwrap()),
        0,
        "a rejected import writes nothing"
    );

    // D28(2), the other half of the same rule: stores written before this gate
    // existed DO hold these values, and export is the only rescue path. The
    // door refuses them; the window must still open. Seeded by raw SQL because
    // `store.import` is now a strict door and can no longer produce the row.
    let c = engine();
    c.task_add(&json!({ "title": "legacy" })).unwrap();
    c.conn()
        .execute(
            "UPDATE tasks SET remind = 'sometime', recurrence = 'every blue moon'",
            [],
        )
        .unwrap();
    let out = c
        .store_export(&json!({}))
        .expect("a reader never refuses stored data");
    assert_eq!(
        out["tasks"][0]["remind"],
        json!("sometime"),
        "carried verbatim to the reader"
    );
    assert_eq!(out["tasks"][0]["recurrence"], json!("every blue moon"));
    assert_eq!(
        count(&c.task_list(&json!({ "all": true })).unwrap()),
        1,
        "and it still lists"
    );
}

/// D17's rule at a new edge: `short_id` arrives from untrusted JSON as an i64
/// and was fed straight into `short_id + 1` to raise the mint floor. At
/// `i64::MAX` that panicked in debug and — far worse — wrapped in release,
/// leaving a floor of `i64::MIN` so the next `add` re-minted a short_id the
/// store already holds, breaking D4. A negative short_id is the same edge from
/// the other side: no minter can ever produce one, so it can only corrupt.
#[test]
fn import_rejects_a_short_id_outside_the_mintable_range() {
    let task = |sid: Value| {
        json!({ "tasks": [
            { "id": "0193aaaa-0000-7000-8000-00000000000a", "short_id": sid,
              "title": "hostile", "status": "pending" },
        ] })
    };

    for sid in [json!(i64::MAX), json!(-1), json!(0)] {
        let e = engine();
        let err = e.store_import(&task(sid.clone())).unwrap_err();
        assert_eq!(
            err.code,
            ErrorCode::BadRequest,
            "short_id {sid}: {}",
            err.message
        );
        assert!(
            err.message.contains(&sid.to_string()),
            "the message must name the offending value: {}",
            err.message
        );
        // Nothing written, and — the part that matters — the mint floor is
        // untouched, so the next task still gets a fresh short_id.
        assert_eq!(count(&e.task_list(&json!({ "all": true })).unwrap()), 0);
        let t = e.task_add(&json!({ "title": "after" })).unwrap();
        assert_eq!(
            t["short_id"],
            json!(1),
            "short_id {sid} corrupted the floor"
        );
    }

    // The largest short_id a minter could have produced still imports, and the
    // floor lands above it. The store is then genuinely full, so the next `add`
    // says so instead of wrapping the counter round to re-mint from `i64::MIN`.
    let e = engine();
    e.store_import(&task(json!(i64::MAX - 1)))
        .expect("the boundary value is legal");
    let err = e.task_add(&json!({ "title": "after" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert!(err.message.contains("exhausted"), "got: {}", err.message);
}

// ---- B2: store.import must pass the same date/duration gate as everyone else -

/// The one payload shape that used to walk straight past every validator: four
/// date-shaped fields read raw out of the JSON and handed to the INSERT. The
/// resulting store said `due whenever`, which no reader downstream can compare,
/// sort or render — the invisible-field failure this project keeps rebuilding.
fn payload_with(field: &str, value: &str) -> Value {
    json!({ "tasks": [{
        "id": "11111111-1111-4111-8111-111111111111",
        "short_id": 1,
        "title": "bad dates",
        "status": "pending",
        field: value,
    }]})
}

#[test]
fn store_import_refuses_dates_and_durations_it_cannot_parse() {
    for (field, value) in [
        ("due", "whenever"),
        ("scheduled", "nope"),
        ("wait", "nah"),
        ("estimate", "soonish"),
    ] {
        let e = engine();
        let err = e
            .store_import(&payload_with(field, value))
            .expect_err(&format!("store.import accepted {field} = {value:?}"));
        assert_eq!(err.code, ErrorCode::BadRequest);
        // Both halves matter: the field says which column, the value says which
        // line of a thousand-task export to edit.
        assert!(
            err.message.contains(field) && err.message.contains(value),
            "the error must name the field and the value: {}",
            err.message
        );
        // A rejected import writes nothing at all (one transaction).
        assert_eq!(
            count(&e.task_list(&json!({})).unwrap()),
            0,
            "a refused import left a row"
        );
    }
}

/// D12's unfiltered round trip must stay BYTE-identical, so routing these four
/// fields through a *normalizing* parser has to be a no-op on values an export
/// wrote. It is only a no-op because the store already holds the canonical form
/// — asserting it here is what stops a future "friendlier" normalizer (local
/// time, a trailing `+00:00`, lowercased ISO durations) from silently breaking
/// the contract while every other test still passes.
#[test]
fn the_date_gate_leaves_an_export_import_round_trip_byte_identical() {
    let a = engine();
    // Deliberately mixed input forms — bare date, naive datetime, full RFC3339,
    // human duration — so the stored values are the parser's own output rather
    // than something that happened to be canonical already.
    // `due` carries the latest of the three dates (#141: `wait`/`scheduled`
    // after `due` is refused) — the input FORM on each field is what this
    // test is about, so the forms stay put and only the dates swap.
    a.task_add(&json!({
        "title": "every date field",
        "due": "2099-01-03",
        "scheduled": "2099-01-02T09:30",
        "wait": "2099-01-01T00:00:00Z",
        "estimate": "1h30m",
    }))
    .unwrap();
    a.task_add(&json!({ "title": "no dates at all" })).unwrap();

    let mut export_a = a.store_export(&json!({})).unwrap();
    let b = engine();
    b.store_import(&json!({ "tasks": export_a["tasks"].clone() }))
        .unwrap();
    let mut export_b = b.store_export(&json!({})).unwrap();

    // #176 added `events` to the document; this test imports a bare `{tasks}`
    // payload ON PURPOSE, to isolate the date gate's own fidelity from the
    // rest of the document, so `b` never had `a`'s `add` events to replay —
    // its own `events` is legitimately `[]`. Blanked on both sides before the
    // comparison, the same way this narrower payload was already never going
    // to carry `projects` or `docs` either.
    export_a["events"] = json!([]);
    export_b["events"] = json!([]);

    assert_eq!(
        serde_json::to_string(&export_a).unwrap(),
        serde_json::to_string(&export_b).unwrap(),
        "the date/duration gate perturbed an unfiltered round trip (D12)"
    );
}

/// The B1 asymmetry, applied to dates: a legacy store written before validation
/// existed must stay readable and exportable, and the export must carry the
/// offending bytes verbatim so the user can see what to fix. Import is the
/// strict door — it refuses and names the value. Same story, same shape.
#[test]
fn a_legacy_bad_date_still_exports_verbatim_and_is_refused_on_the_way_back_in() {
    let e = engine();
    e.task_add(&json!({ "title": "written before the gate existed" }))
        .unwrap();
    e.conn()
        .execute("UPDATE tasks SET due = 'whenever'", [])
        .unwrap();

    let exported = e
        .store_export(&json!({}))
        .expect("export is the escape hatch; it must survive");
    assert_eq!(
        exported["tasks"][0]["due"],
        json!("whenever"),
        "export must not launder it"
    );

    let err = engine()
        .store_import(&exported)
        .expect_err("store.import must stay strict");
    assert!(
        err.message.contains("whenever"),
        "the error must name the value: {}",
        err.message
    );
}

/// B2 closed `due`/`scheduled`/`wait`/`estimate` and stopped there, so
/// `created`, `modified` and `completed` — written by the same export, read by
/// the same INSERT — walked straight past the gate. `"created":"not-a-date"`
/// imported with rc=0 and came back out of the next export verbatim, and
/// `created` is worse than the rest: `urgency::score` reads it, so the garbage
/// also silently flattened the ranking every list is sorted by.
///
/// The field list is DERIVED from a real export rather than hand-written: any
/// future timestamp column an export starts emitting joins this guard the day
/// it appears, instead of the day someone remembers to add it here. That is the
/// difference between a guard and a list that rots (D30).
#[test]
fn store_import_gates_every_timestamp_field_an_export_emits() {
    let seed = engine();
    seed.task_add(
        &json!({ "title": "carries every timestamp", "due": "2099-01-01",
    // `wait`/`scheduled` in the PAST: they still export as RFC3339 instants,
    // but leave the task pending rather than backlog, so `done` below is a legal
    // transition and `completed` actually gets filled.
                           "scheduled": "2020-01-02", "wait": "2020-01-03" }),
    )
    .unwrap();
    seed.task_done(&json!({ "ref": "1" })).unwrap(); // fills `completed`
    let exported = seed.store_export(&json!({})).unwrap();
    let task = exported["tasks"][0].as_object().expect("one exported task");

    // "Timestamp-shaped" is decided by the exported VALUE, not by a name list:
    // anything the store wrote as an RFC3339 instant is a field a reader will
    // later parse, and therefore a field import must not accept garbage in.
    let stamped: Vec<String> = task
        .iter()
        .filter(|(_, v)| {
            v.as_str()
                .and_then(|s| s.parse::<jiff::Timestamp>().ok())
                .is_some()
        })
        .map(|(k, _)| k.clone())
        .collect();
    for want in [
        "created",
        "modified",
        "completed",
        "due",
        "scheduled",
        "wait",
    ] {
        assert!(
            stamped.contains(&want.to_string()),
            "export stopped emitting {want}: {stamped:?}"
        );
    }

    for field in &stamped {
        let mut bad = task.clone();
        bad.insert(field.clone(), json!("not-a-date"));
        let e = engine();
        let err = e
            .store_import(&json!({ "tasks": [Value::Object(bad)] }))
            .expect_err(&format!("store.import accepted {field} = \"not-a-date\""));
        assert_eq!(err.code, ErrorCode::BadRequest, "{field}: {}", err.message);
        assert!(
            err.message.contains(field.as_str()) && err.message.contains("not-a-date"),
            "the error must name the field and the value: {}",
            err.message
        );
        // One transaction: a refused import leaves the store untouched, so the
        // garbage cannot survive as a half-written row either.
        assert_eq!(
            count(&e.task_list(&json!({})).unwrap()),
            0,
            "{field}: a refused import left a row"
        );
    }
}
