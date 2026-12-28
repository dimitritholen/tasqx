//! An `undo` on one computer, after the other already had the change (D389).

use super::*;

/// Two stores that hold one task, under the same id and with the same log.
struct Pair {
    a: Engine,
    b: Engine,
    task: String,
}

impl Pair {
    fn new() -> Pair {
        let a = Engine::open_in_memory().unwrap();
        let b = Engine::open_in_memory().unwrap();
        let added = a.task_add(&json!({ "title": "shared" })).unwrap();
        let task = added["id"].as_str().unwrap().to_string();
        let pair = Pair { a, b, task };
        pair.sync();
        pair
    }

    fn sync(&self) {
        self.pause();
        merge_into(&self.b, &self.a);
        merge_into(&self.a, &self.b);
        self.pause();
    }

    /// So that what follows has a later stamp in both stores.
    fn pause(&self) {
        tick(&[&self.a, &self.b]);
    }

    fn note(&self, on: &Engine, body: &str) -> String {
        let made = on
            .annotation_add(&json!({ "ref": self.task, "body": body }))
            .unwrap();
        made["annotation"]["id"].as_str().unwrap().to_string()
    }

    fn modify(&self, on: &Engine, set: Value) {
        on.task_modify(&json!({ "ref": self.task, "set": set }))
            .unwrap();
    }

    fn adjust(&self, on: &Engine, delta: &str) {
        on.task_adjust_tracked(&json!({ "ref": self.task, "delta": delta, "reason": "test" }))
            .unwrap();
    }

    /// The same in both stores, or the merge did not converge.
    fn both(&self, what: impl Fn(&Value) -> Value) -> Value {
        let (a, b) = (
            what(&exported_row(&self.a, &self.task)),
            what(&exported_row(&self.b, &self.task)),
        );
        assert_eq!(a, b, "the two stores differ");
        a
    }

    fn notes(&self) -> Value {
        self.both(|row| {
            let notes = row["annotations"].as_array().into_iter().flatten();
            notes.map(|n| n["body"].clone()).collect()
        })
    }

    fn tracked(&self) -> Value {
        self.both(|row| {
            json!([
                row["tracked_seconds"].as_i64().unwrap_or(0),
                row["tracked_adjustment_seconds"].as_i64().unwrap_or(0)
            ])
        })
    }
}

fn undo(e: &Engine) {
    e.event_revert_with(&json!({})).unwrap();
}

#[test]
fn an_undone_note_goes_from_the_other_store_and_stays_away() {
    let p = Pair::new();
    p.note(&p.a, "stays");
    p.note(&p.a, "a mistake");
    p.sync();
    assert_eq!(p.notes(), json!(["stays", "a mistake"]));

    undo(&p.a);
    p.sync();
    assert_eq!(p.notes(), json!(["stays"]));
    p.sync();
    assert_eq!(p.notes(), json!(["stays"]));
}

#[test]
fn an_undone_change_of_tracked_time_is_gone_from_both_stores() {
    let p = Pair::new();
    p.adjust(&p.a, "10m");
    p.sync();
    p.modify(&p.a, json!({ "tracked": "2h" }));
    p.sync();
    assert_eq!(p.tracked(), json!([7200, 0]));

    undo(&p.a);
    p.sync();
    assert_eq!(p.tracked(), json!([600, 600]));
}

/// Time the other store added while the undo was not there yet is its own.
#[test]
fn an_undone_change_of_tracked_time_keeps_what_the_other_store_added() {
    let p = Pair::new();
    p.modify(&p.a, json!({ "tracked": "2h" }));
    p.sync();
    p.adjust(&p.b, "5m");
    p.pause();

    undo(&p.a);
    p.sync();
    assert_eq!(p.tracked(), json!([300, 300]));
}

/// `modify status:cancelled` folds the running interval into the total; its
/// undo runs the clock again from where it was.
#[test]
fn an_undone_cancel_by_modify_gives_its_time_back_in_both_stores() {
    let p = Pair::new();
    p.a.task_start(&json!({ "ref": p.task })).unwrap();
    let hour_ago = (crate::clock::now() - jiff::SignedDuration::from_hours(1)).to_string();
    p.a.conn
        .execute(
            "UPDATE tasks SET active_since = ?1",
            rusqlite::params![hour_ago],
        )
        .unwrap();
    p.a.conn
        .execute(
            "UPDATE events SET ts = ?1 WHERE op = 'start'",
            rusqlite::params![hour_ago],
        )
        .unwrap();
    p.pause();
    p.modify(&p.a, json!({ "status": "cancelled" }));
    p.sync();
    let total = p.tracked()[0].as_i64().unwrap();
    assert!((3600..3700).contains(&total), "{total}");

    undo(&p.a);
    p.sync();
    assert_eq!(p.both(|row| row["status"].clone()), json!("active"));
    assert_eq!(p.tracked(), json!([0, 0]));
}

/// The undo cannot have known of an edit elsewhere, and that text is work.
#[test]
fn a_note_that_the_other_store_edited_before_the_undo_came_is_kept() {
    let p = Pair::new();
    let note = p.note(&p.a, "a draft");
    p.sync();
    p.b.annotation_update(&json!({
        "ref": p.task, "annotation_id": note, "body": "worked out on b"
    }))
    .unwrap();
    p.pause();

    undo(&p.a);
    p.sync();
    assert_eq!(p.notes(), json!(["worked out on b"]));
}

/// D113 scrubs the text of a note for being a possible secret. An undo is no
/// such removal: the other store's log keeps the text, like the first one's.
#[test]
fn an_undone_note_keeps_its_text_in_the_log_and_loses_its_links() {
    let p = Pair::new();
    let note = p.note(&p.a, "a mistake");
    p.sync();
    let link = json!({
        "from": format!("annotation:{note}"), "to": format!("task:{}", p.task),
        "relation": "references"
    });
    p.b.link_add(&link).unwrap();
    p.pause();

    undo(&p.a);
    p.sync();
    for store in [&p.a, &p.b] {
        let doc = store.store_export(&json!({})).unwrap();
        let events = doc["events"].as_array().unwrap();
        let add = events.iter().find(|e| e["op"] == "annotation.add").unwrap();
        assert_eq!(add["payload"]["body"], json!("a mistake"));
        assert_eq!(doc["links"].as_array().map_or(0, Vec::len), 0, "{doc}");
    }
}

/// An edit that was taken back first is no work to keep. This version refuses
/// that second undo, so the log is written here as a later one can bring it.
#[test]
fn a_note_whose_edit_was_undone_too_is_gone() {
    let event = |id: &str, op: &str, payload: Value| field_merge::LoggedEvent {
        id: id.to_string(),
        op: op.to_string(),
        payload,
        ts: format!("2026-09-0{id}T00:00:00Z"),
    };
    let undo = |id, reverted, op| {
        event(
            id,
            "undo",
            json!({ "reverted": reverted, "reverted_op": op }),
        )
    };
    let mut log = vec![
        event("1", "annotation.add", json!({ "id": "n", "body": "one" })),
        event(
            "2",
            "annotation.update",
            json!({ "id": "n", "body": "two" }),
        ),
        undo("4", "1", "annotation.add"),
    ];
    let gone = |log: &[field_merge::LoggedEvent]| {
        let key = merge_removals::annotation_key("n");
        merge_removals::task_ledger(log).removal(&[key]).is_some()
    };
    assert!(!gone(&log), "the edit stands");
    log.push(undo("3", "2", "annotation.update"));
    assert!(gone(&log), "nobody's text is left");
}

/// How often a text is in the file of a store, in the notes or the log.
fn held(e: &Engine, text: &str) -> i64 {
    let count = "SELECT (SELECT COUNT(*) FROM events WHERE instr(payload, ?1) > 0) \
                 + (SELECT COUNT(*) FROM annotations WHERE instr(body, ?1) > 0)";
    e.conn.query_row(count, [text], |r| r.get(0)).unwrap()
}

/// D113: a removed note may hold a secret, so the text goes from every store,
/// also from one that has no row of it any more.
#[test]
fn a_removal_scrubs_the_text_of_a_note_that_an_undo_already_took() {
    let p = Pair::new();
    let note = p.note(&p.a, "hunter2");
    p.sync();
    let c = Engine::open_in_memory().unwrap();
    merge_into(&c, &p.a);
    p.pause();
    undo(&p.a);
    p.sync();
    c.annotation_remove(&json!({ "ref": p.task, "annotation_id": note }))
        .unwrap();
    p.pause();

    merge_into(&p.b, &c);
    merge_into(&p.a, &p.b);
    merge_into(&c, &p.a);
    for (store, e) in [("a", &p.a), ("b", &p.b), ("c", &c)] {
        assert_eq!(held(e, "hunter2"), 0, "{store} still has the text");
    }
}

#[test]
fn a_later_change_of_the_title_does_not_bring_the_old_text_of_a_note_back() {
    let p = Pair::new();
    let note = p.note(&p.a, "a draft");
    p.sync();
    let c = Engine::open_in_memory().unwrap();
    merge_into(&c, &p.a);
    p.pause();
    p.b.annotation_update(&json!({
        "ref": p.task, "annotation_id": note, "body": "worked out on b"
    }))
    .unwrap();
    p.pause();
    undo(&p.a);
    p.sync();
    p.modify(&c, json!({ "title": "renamed on c" }));
    p.pause();

    merge_into(&p.b, &c);
    merge_into(&p.a, &p.b);
    assert_eq!(p.both(|row| row["title"].clone()), json!("renamed on c"));
    assert_eq!(p.notes(), json!(["worked out on b"]));
    merge_into(&c, &p.a);
    assert_eq!(
        exported_row(&c, &p.task)["annotations"][0]["body"],
        json!("worked out on b")
    );
}

/// Move the newest event with `op`, and what it wrote, to `ago` minutes ago.
fn date_back(e: &Engine, op: &str, ago: i64) -> String {
    let at = (crate::clock::now() - jiff::SignedDuration::from_mins(ago)).to_string();
    let newest = "SELECT MAX(rowid) FROM events WHERE op = ?2";
    let sql = format!("UPDATE events SET ts = ?1 WHERE rowid = ({newest})");
    e.conn.execute(&sql, [&at, op]).unwrap();
    at
}

fn start(p: &Pair, e: &Engine, ago: i64) {
    e.task_start(&json!({ "ref": p.task })).unwrap();
    let at = date_back(e, "start", ago);
    let sql = "UPDATE tasks SET active_since = ?1 WHERE status = 'active'";
    e.conn.execute(sql, [&at]).unwrap();
    let sql = "UPDATE events SET payload = json_set(payload, '$.interval_started', ?1) \
               WHERE op = 'start'";
    e.conn.execute(sql, [&at]).unwrap();
}

/// A cancel by `modify` at `ago` minutes ago, with the total it had then.
fn cancel(p: &Pair, e: &Engine, ago: i64, minutes: i64) {
    p.modify(e, json!({ "status": "cancelled" }));
    date_back(e, "modify", ago);
    let sql = "UPDATE tasks SET tracked_seconds = ?1";
    e.conn.execute(sql, [minutes * 60]).unwrap();
}

/// Both cancelled one interval and one took that back: the clock runs from the
/// start again, so what the other cancel folded in is in it already.
#[test]
fn an_interval_that_runs_again_is_not_counted_from_the_other_cancel_too() {
    let p = Pair::new();
    start(&p, &p.a, 30);
    p.sync();
    cancel(&p, &p.a, 20, 10);
    cancel(&p, &p.b, 10, 20);

    undo(&p.a);
    p.sync();
    assert_eq!(p.both(|row| row["status"].clone()), json!("active"));
    assert_eq!(p.tracked(), json!([0, 0]));
}

/// D189 banks an interval that nobody closed up to the first event after it. An
/// undone change is still a sign of when that store was at work.
#[test]
fn an_undone_change_still_bounds_the_time_of_an_interval_left_open() {
    let p = Pair::new();
    start(&p, &p.a, 60);
    p.modify(&p.a, json!({ "title": "wrong" }));
    date_back(&p.a, "modify", 50);
    undo(&p.a);
    date_back(&p.a, "undo", 30);
    p.b.task_done(&json!({ "ref": p.task })).unwrap();

    p.sync();
    assert_eq!(p.both(|row| row["status"].clone()), json!("done"));
    assert_eq!(p.tracked(), json!([600, 0]));
}

/// A document cannot name a note of another task in a removal and scrub it,
/// with a row or without one.
#[test]
fn a_removal_does_not_scrub_the_undone_note_of_another_task() {
    let p = Pair::new();
    let note = p.note(&p.a, "of the first task");
    undo(&p.a);
    let other = p.a.task_add(&json!({ "title": "other" })).unwrap();
    let mut doc = p.a.store_export(&json!({})).unwrap();
    doc["merge"] = json!(true);
    doc["events"].as_array_mut().unwrap().push(json!({
        "id": crate::clock::uuid_v7().to_string(), "entity": "task", "entity_id": other["id"],
        "op": "annotation.remove", "payload": { "id": note },
        "ts": crate::clock::now().to_string()
    }));
    p.a.store_import(&doc).unwrap();
    assert_eq!(held(&p.a, "of the first task"), 2, "the add and its undo");
}

/// This log does not have the edits that a note got on another task, so an edit
/// from before it came back is not its latest text.
#[test]
fn a_note_that_was_away_does_not_get_an_older_edit_back() {
    let event = |n: u8, op: &str, body: &str| field_merge::LoggedEvent {
        id: n.to_string(),
        op: op.to_string(),
        payload: json!({ "id": "n", "body": body }),
        ts: format!("2026-09-0{n}T00:00:00Z"),
    };
    let mut log = vec![
        event(1, "annotation.update", "old"),
        event(2, "annotation.move", ""),
    ];
    let texts = |log: &[field_merge::LoggedEvent]| {
        let ledger = merge_removals::task_ledger(log);
        let texts = ledger.edited_notes().map(|(_, text)| text.to_string());
        texts.collect::<Vec<_>>()
    };
    assert!(texts(&log).is_empty());
    log.push(event(3, "annotation.update", "new"));
    assert_eq!(texts(&log), ["new"]);
}
