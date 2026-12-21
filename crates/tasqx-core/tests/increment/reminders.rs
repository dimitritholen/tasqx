//! Reminders: the field on a task, the firing of one, and what a recurring
//! instance inherits (§9).

use crate::common::engine;
use crate::support::{count, plus_hours};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;
use tasqx_core::{Engine, ErrorCode};

// ---- §9: reminders — the API/schema surface ---------------------------------

/// The `remind` field as seen through `task.list`, for `short_id`.
fn remind_of(e: &Engine, short_id: i64) -> serde_json::Value {
    let list = e.task_list(&json!({ "filter": "" })).unwrap();
    list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["short_id"] == short_id)
        .expect("task present in task.list")["remind"]
        .clone()
}

#[test]
fn remind_is_stored_canonically_and_surfaced_in_task_list() {
    let e = engine();
    // A due-anchored offset stays symbolic (it must re-anchor when due moves).
    let a = e
        .task_add(&json!({ "title": "ship", "due": "2099-01-01T00:00:00Z", "remind": "-60m" }))
        .unwrap();
    // `-60m` normalizes to the canonical `-1h`.
    assert_eq!(remind_of(&e, a["short_id"].as_i64().unwrap()), json!("-1h"));

    // An absolute expression resolves ONCE, at set time, to RFC3339.
    let b = e
        .task_add(&json!({ "title": "call", "remind": "2099-01-01T09:00:00Z" }))
        .unwrap();
    assert_eq!(
        remind_of(&e, b["short_id"].as_i64().unwrap()),
        json!("2099-01-01T09:00:00Z")
    );

    // Quiet by default (§9): no remind key => no reminder, ever.
    let c = e
        .task_add(&json!({ "title": "no reminder", "due": "2099-01-01T00:00:00Z" }))
        .unwrap();
    assert_eq!(remind_of(&e, c["short_id"].as_i64().unwrap()), json!(null));
}

#[test]
fn task_add_rejects_an_invalid_remind_spec() {
    let e = engine();
    let err = e
        .task_add(&json!({ "title": "bad", "due": "2099-01-01T00:00:00Z", "remind": "-1x" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    // The add is rejected as a whole — no half-created task.
    assert_eq!(count(&e.task_list(&json!({ "filter": "" })).unwrap()), 0);
}

#[test]
fn task_modify_sets_and_clears_remind() {
    let e = engine();
    let t = e
        .task_add(&json!({ "title": "ship", "due": "2099-01-01T00:00:00Z" }))
        .unwrap();
    let sid = t["short_id"].as_i64().unwrap();
    assert_eq!(remind_of(&e, sid), json!(null));

    e.task_modify(&json!({ "ref": sid, "set": { "remind": "-2h" } }))
        .unwrap();
    assert_eq!(remind_of(&e, sid), json!("-2h"));

    // null is the sanctioned "stop reminding me" path.
    e.task_modify(&json!({ "ref": sid, "set": { "remind": null } }))
        .unwrap();
    assert_eq!(remind_of(&e, sid), json!(null));

    // A bad spec is rejected and leaves the field untouched.
    e.task_modify(&json!({ "ref": sid, "set": { "remind": "-1h" } }))
        .unwrap();
    let err = e
        .task_modify(&json!({ "ref": sid, "set": { "remind": "nope" } }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert_eq!(
        remind_of(&e, sid),
        json!("-1h"),
        "a rejected modify changes nothing"
    );
}

#[test]
fn remind_survives_an_export_import_round_trip_byte_identically() {
    let a = engine();
    a.task_add(&json!({
        "title": "offset reminder",
        "due": "2099-01-01T00:00:00Z",
        "remind": "-1h"
    }))
    .unwrap();
    a.task_add(&json!({ "title": "absolute reminder", "remind": "2099-01-01T09:00:00Z" }))
        .unwrap();

    let export_a = a.store_export(&json!({})).unwrap();
    assert_eq!(
        export_a["tasks"][0]["remind"],
        json!("-1h"),
        "export carries the spec"
    );
    assert_eq!(
        export_a["tasks"][1]["remind"],
        json!("2099-01-01T09:00:00Z")
    );

    let b = engine();
    b.store_import(&json!({ "tasks": export_a["tasks"].clone() }))
        .unwrap();
    let export_b = b.store_export(&json!({})).unwrap();

    // #176 added `events` to the document; this test imports a bare `{tasks}`
    // payload ON PURPOSE, to isolate `remind`'s own fidelity from the rest of
    // the document, so `b` never had `a`'s `add` events to replay — its own
    // `events` is legitimately `[]`. Blanked on both sides before the
    // whole-export comparison below, the same way this narrower payload was
    // already never going to carry `projects` or `docs` either.
    let mut export_a = export_a;
    let mut export_b = export_b;
    export_a["events"] = json!([]);
    export_b["events"] = json!([]);

    // The whole export must be byte-identical, not merely equivalent.
    assert_eq!(
        serde_json::to_string(&export_a).unwrap(),
        serde_json::to_string(&export_b).unwrap(),
        "remind must round-trip byte-identically"
    );
}

#[test]
fn reminder_fire_is_idempotent_through_the_public_api() {
    let e = engine();
    let t = e
        .task_add(&json!({ "title": "ship", "due": "2099-01-01T00:00:00Z", "remind": "-1h" }))
        .unwrap();
    let sid = t["short_id"].as_i64().unwrap();
    let at = "2098-12-31T23:00:00Z";

    let first = e.reminder_fire(&json!({ "ref": sid, "at": at })).unwrap();
    assert_eq!(first["fired"], json!(true));
    assert_eq!(first["short_id"], json!(sid));

    let second = e.reminder_fire(&json!({ "ref": sid, "at": at })).unwrap();
    assert_eq!(
        second["fired"],
        json!(false),
        "the same instant never fires twice"
    );

    // Exactly one `reminded` event — the dedupe record AND the push surface.
    let evts = e.event_list(&json!({ "ref": sid, "limit": 100 })).unwrap();
    let reminded: Vec<_> = evts["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["op"] == json!("reminded"))
        .collect();
    assert_eq!(reminded.len(), 1);

    // A DIFFERENT instant on the same task is a different reminder and fires.
    let other = e
        .reminder_fire(&json!({ "ref": sid, "at": "2098-12-30T23:00:00Z" }))
        .unwrap();
    assert_eq!(other["fired"], json!(true));
}

/// **`at` is the one date input in the tool that deliberately does NOT take the
/// `due:` grammar, and the message has to say so.**
///
/// D33 unified every date a human types onto `datetime::parse_when`. `at` is not
/// one: `scheduler::fire` supplies it as `p.at.to_string()`, the already-resolved
/// instant of the reminder, and `storage::already_reminded` compares it to the
/// stored payload by **exact string match**. That makes `at` an identifier for a
/// specific scheduled reminder, not a moment the caller picks — so a relative
/// spelling is not a friendlier way to say the same thing, it is a different
/// instant. `at: "tomorrow"` would resolve to something that matches no pending
/// reminder, write a `reminded` row that dedupes nothing, and leave the real
/// reminder free to fire again: a silent double-notify plus a junk audit row.
///
/// So the refusal stays, and this test pins the *reason* being in the text. The
/// old message ("`at` must be RFC3339") implied the caller should have typed the
/// date differently, which invites exactly the retry that cannot work.
#[test]
fn reminder_fire_refuses_a_relative_at_and_says_why_rather_than_blaming_the_spelling() {
    let e = engine();
    let sid = e
        .task_add(&json!({ "title": "ship", "due": "2099-01-01T00:00:00Z", "remind": "-1h" }))
        .unwrap()["short_id"]
        .clone();

    // Every one of these is a spelling `due:` accepts, which is the whole point:
    // the exception is deliberate and must not be quietly closed by a later
    // "unify the last date input" pass.
    for loose in ["tomorrow", "friday", "in 3 days", "eom", "2026-07-25"] {
        let err = e
            .reminder_fire(&json!({ "ref": sid, "at": loose }))
            .expect_err(&format!(
                "`at` must stay strict, but {loose:?} was accepted"
            ));
        assert_eq!(err.code, ErrorCode::BadRequest, "for at:{loose:?}");
        assert!(
            err.message.contains(loose),
            "must name the value; got {:?}",
            err.message
        );
        // The two facts that turn "you typed it wrong" into "this field is not
        // yours to type": it identifies a scheduled reminder, and it is the
        // dedupe key. Asserted as substrings so the sentence can be reworded
        // but not hollowed out.
        assert!(
            err.message.contains("dedupe"),
            "the message must say `at` is the dedupe key, not just the wrong format; got {:?}",
            err.message
        );
        assert!(
            err.message.contains("scheduler"),
            "the message must say the scheduler supplies it; got {:?}",
            err.message
        );
    }
}

#[test]
fn reminder_fire_normalizes_at_so_equivalent_instants_dedupe() {
    let e = engine();
    let t = e
        .task_add(&json!({ "title": "ship", "remind": "2099-01-01T09:00:00Z" }))
        .unwrap();
    let sid = t["short_id"].as_i64().unwrap();

    let first = e
        .reminder_fire(&json!({ "ref": sid, "at": "2099-01-01T09:00:00Z" }))
        .unwrap();
    assert_eq!(first["fired"], json!(true));
    // Same instant, different spelling: must NOT read as a new reminder.
    let same = e
        .reminder_fire(&json!({ "ref": sid, "at": "2099-01-01T11:00:00+02:00" }))
        .unwrap();
    assert_eq!(
        same["fired"],
        json!(false),
        "offset spelling must not defeat dedupe"
    );
}

#[test]
fn reminder_fire_does_not_bump_rev_or_modified() {
    let e = engine();
    let t = e
        .task_add(&json!({ "title": "ship", "due": "2099-01-01T00:00:00Z", "remind": "-1h" }))
        .unwrap();
    let sid = t["short_id"].as_i64().unwrap();
    let before = e.task_get(&json!({ "ref": sid })).unwrap();

    e.reminder_fire(&json!({ "ref": sid, "at": "2098-12-31T23:00:00Z" }))
        .unwrap();
    let after = e.task_get(&json!({ "ref": sid })).unwrap();

    // A reminder is a fact about time passing, not an edit: bumping `_rev` would
    // spuriously break a client holding `expected_rev`.
    assert_eq!(
        before["_rev"], after["_rev"],
        "reminder.fire must not bump _rev"
    );
    assert_eq!(
        before["modified"], after["modified"],
        "reminder.fire must not touch modified"
    );
}

#[test]
fn reminder_fire_rejects_a_non_rfc3339_instant() {
    let e = engine();
    let t = e
        .task_add(&json!({ "title": "ship", "remind": "2099-01-01T09:00:00Z" }))
        .unwrap();
    let err = e
        .reminder_fire(&json!({ "ref": t["short_id"], "at": "friday" }))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}

#[test]
fn a_recurring_instance_carries_its_reminder_forward() {
    let e = engine();
    // Offset reminder: symbolic, so it re-anchors onto the spawned instance's due.
    let t = e
        .task_add(&json!({
            "title": "water plants",
            "due": plus_hours(1),
            "remind": "-30m",
            "recurrence": "every 3 days"
        }))
        .unwrap();
    let done = e.task_done(&json!({ "ref": t["short_id"] })).unwrap();
    let spawned = done["spawned"]["short_id"].as_i64().unwrap();
    assert_eq!(
        remind_of(&e, spawned),
        json!("-30m"),
        "the offset rides along unchanged"
    );
}

#[test]
fn a_recurring_instance_shifts_an_absolute_reminder_instead_of_inheriting_the_past() {
    let e = engine();
    // Absolute reminder 30m before a due 2h out.
    let due = plus_hours(2);
    let remind_at = (due.parse::<Timestamp>().unwrap() - SignedDuration::from_mins(30)).to_string();
    let t = e
        .task_add(&json!({
            "title": "weekly report",
            "due": due,
            "remind": remind_at,
            "recurrence": "every 1 weeks"
        }))
        .unwrap();

    let done = e.task_done(&json!({ "ref": t["short_id"] })).unwrap();
    let spawned = done["spawned"]["short_id"].as_i64().unwrap();
    let got = remind_of(&e, spawned);
    let got_ts = got.as_str().unwrap().parse::<Timestamp>().unwrap();

    // It must move with the instance, not sit in the past firing immediately.
    assert!(
        got_ts > tasqx_core::clock::now(),
        "a spawned absolute reminder must be in the future"
    );
    let new_due = done["spawned"]["due"]
        .as_str()
        .unwrap()
        .parse::<Timestamp>()
        .unwrap();
    assert_eq!(
        new_due.as_second() - got_ts.as_second(),
        30 * 60,
        "the reminder keeps its offset from the new due"
    );
}
