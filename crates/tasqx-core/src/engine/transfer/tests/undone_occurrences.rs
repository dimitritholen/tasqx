//! The next occurrence that an `undo` of `done` removed, after a merge with a
//! store that still has it (D373).

use super::*;

/// Two stores that both hold R, done, and O, the occurrence that made.
struct Pair {
    a: Engine,
    b: Engine,
    r: String,
    o: String,
}

fn occurrences(e: &Engine) -> Vec<Value> {
    let doc = e.store_export(&json!({})).unwrap();
    let tasks = doc["tasks"].as_array().unwrap().iter();
    tasks
        .filter(|t| t["spawned_from"].is_string())
        .cloned()
        .collect()
}

fn ids(e: &Engine) -> Vec<String> {
    let id = |t: &Value| t["id"].as_str().unwrap().to_string();
    occurrences(e).iter().map(id).collect()
}

fn done(e: &Engine, task: &str) {
    e.task_done(&json!({ "ref": task })).unwrap();
}

fn undo(e: &Engine) {
    revert(e, &json!({})).unwrap();
}

/// Both have R with a note and a check; A has completed it and B knows.
fn both_have_the_next_one() -> Pair {
    let (a, b) = (
        Engine::open_in_memory().unwrap(),
        Engine::open_in_memory().unwrap(),
    );
    let r = json!({ "title": "R", "recurrence": "every day", "due": "2099-01-01T00:00:00Z" });
    let r = a.task_add(&r).unwrap()["id"].as_str().unwrap().to_string();
    a.annotation_add(&json!({ "ref": r, "body": "What R is" }))
        .unwrap();
    a.check_add(&json!({ "ref": r, "body": "R is right" }))
        .unwrap();
    merge_into(&b, &a);
    tick(&[&a, &b]);
    done(&a, &r);
    merge_into(&b, &a);
    tick(&[&a, &b]);
    let o = ids(&b).pop().expect("the next one");
    Pair { a, b, r, o }
}

/// Merge both ways, and check that a further round changes and logs nothing.
fn settle(first: &Engine, second: &Engine) {
    merge_into(first, second);
    merge_into(second, first);
    for (into, from) in [(first, second), (second, first)] {
        let again = merge_into(into, from);
        for key in ["events_logged", "events_imported"] {
            assert_eq!(again[key], json!(0), "at rest: {again}");
        }
    }
}

#[test]
fn an_undone_completion_takes_its_occurrence_along_everywhere() {
    for a_first in [true, false] {
        let Pair { a, b, r, .. } = both_have_the_next_one();
        undo(&a);
        match a_first {
            true => settle(&a, &b),
            false => settle(&b, &a),
        }
        for e in [&a, &b] {
            assert_eq!(ids(e), Vec::<String>::new());
            assert_eq!(exported_row(e, &r)["status"], json!("pending"));
        }
    }
}

/// B's copy only passes through A, so A says nothing of it.
#[test]
fn an_occurrence_that_comes_in_and_goes_again_is_not_reported() {
    let Pair { a, b, o, .. } = both_have_the_next_one();
    undo(&a);
    // B's #2 gets another number on its way in.
    a.task_add(&json!({ "title": "Other" })).unwrap();
    let short = "UPDATE tasks SET short_id = ?1 WHERE id = ?2";
    let other = "SELECT short_id FROM tasks WHERE title = 'Other'";
    let taken: i64 = a.conn.query_row(other, [], |r| r.get(0)).unwrap();
    b.conn.execute(short, params![taken, o]).unwrap();

    let merged = merge_into(&a, &b);
    assert_eq!(merged["imported"], json!(1), "only R: {merged}");
    assert_eq!(merged["renumbered"], json!([]), "{merged}");
    assert_eq!(merged["events_logged"], json!(0), "{merged}");
}

/// An open screen and a sync know of a write by its event, also when the undo
/// itself came in before this version.
#[test]
fn a_removal_here_is_in_the_log() {
    let Pair { a, b, r, .. } = both_have_the_next_one();
    undo(&a);
    let undone = a.store_export(&json!({})).unwrap();
    let mut events = undone["events"].as_array().unwrap().clone();
    let undo = events.pop().unwrap();
    assert_eq!(undo["op"], json!("undo"));
    let insert = "INSERT INTO events (id, entity, entity_id, op, payload, ts) \
                  VALUES (?1, 'task', ?2, 'undo', ?3, ?4)";
    let text = |key: &str| undo[key].as_str().unwrap().to_string();
    let row = params![text("id"), r, undo["payload"].to_string(), text("ts")];
    b.conn.execute(insert, row).unwrap();

    merge_into(&b, &a);
    let log = "SELECT COUNT(*) FROM events WHERE entity_id = ?1 AND op = 'import' \
               AND payload LIKE '%removed_spawn%'";
    let told: i64 = b.conn.query_row(log, params![r], |r| r.get(0)).unwrap();
    assert_eq!(told, 1);
}

/// What somebody can do with O on B.
fn work_on(b: &Engine, o: &str, how: &str) {
    let on = json!({ "ref": o });
    let other = || b.task_add(&json!({ "title": "Other" })).unwrap()["id"].clone();
    match how {
        "edited" => b.task_modify(&json!({ "ref": o, "set": { "title": "Mine" } })),
        "annotated" => b.annotation_add(&json!({ "ref": o, "body": "Mine" })),
        "started" => b.task_start(&on),
        "completed" => b.task_done(&on),
        "cancelled" => b.task_cancel(&on),
        "blocks" => b.dependency_add(&json!({ "ref": other(), "depends_on": o })),
        "is blocked" => b.dependency_add(&json!({ "ref": o, "depends_on": other() })),
        "linked" => b.link_add(&json!({ "from": other(), "to": o, "relation": "references" })),
        "note linked" => {
            let note = "SELECT 'annotation:' || id FROM annotations WHERE task_id = ?1";
            let note: String = b.conn.query_row(note, params![o], |r| r.get(0)).unwrap();
            b.link_add(&json!({ "from": other(), "to": note, "relation": "references" }))
        }
        other => panic!("{other}"),
    }
    .unwrap_or_else(|e| panic!("{how}: {}", e.message));
}

#[test]
fn an_occurrence_that_somebody_worked_on_elsewhere_stays() {
    let ways = [
        "edited",
        "annotated",
        "started",
        "completed",
        "cancelled",
        "blocks",
        "is blocked",
        "linked",
        "note linked",
    ];
    for how in ways {
        for a_first in [true, false] {
            let Pair { a, b, o, .. } = both_have_the_next_one();
            work_on(&b, &o, how);
            undo(&a);
            match a_first {
                true => settle(&a, &b),
                false => settle(&b, &a),
            }
            for e in [&a, &b] {
                assert!(ids(e).contains(&o), "{how}, a first: {a_first}");
            }
        }
    }
}

/// The new occurrence stays and the old one goes. With R on another day, nothing
/// says any more what the old one was made of, so that stays as well.
#[test]
fn done_again_after_the_undo_leaves_the_new_occurrence() {
    for moved in [false, true] {
        let Pair { a, b, r, o } = both_have_the_next_one();
        undo(&a);
        if moved {
            let due = json!({ "ref": r, "set": { "due": "2099-03-01T00:00:00Z" } });
            a.task_modify(&due).unwrap();
        }
        tick(&[&a, &b]);
        done(&a, &r);
        let new = ids(&a).pop().expect("the new one");
        assert_ne!(new, o);
        settle(&b, &a);
        for e in [&a, &b] {
            assert!(ids(e).contains(&new), "moved: {moved}");
            assert_eq!(ids(e).contains(&o), moved, "moved: {moved}");
        }
    }
}

/// D191: `done` spawns nothing into a filled slot. B did R again while it still
/// had the old O, so O is what comes after that.
#[test]
fn an_occurrence_that_a_later_completion_counts_on_stays() {
    let Pair { a, b, r, o } = both_have_the_next_one();
    undo(&a);
    tick(&[&a, &b]);
    b.task_reopen(&json!({ "ref": r })).unwrap();
    tick(&[&a, &b]);
    done(&b, &r);
    assert_eq!(ids(&b), [o.as_str()]);
    settle(&a, &b);
    for e in [&a, &b] {
        assert_eq!(ids(e), [o.as_str()]);
        assert_eq!(exported_row(e, &r)["status"], json!("done"));
    }
}

/// D191 with an undo between: both completed R, A took its own back. Also when B
/// had already folded the two into A's, which is then what is left of both.
#[test]
fn the_occurrence_of_the_other_completion_stays() {
    for folded in [false, true] {
        let (a, b) = (
            Engine::open_in_memory().unwrap(),
            Engine::open_in_memory().unwrap(),
        );
        let r = json!({ "title": "R", "recurrence": "every day", "due": "2099-01-01T00:00:00Z" });
        let r = a.task_add(&r).unwrap()["id"].as_str().unwrap().to_string();
        merge_into(&b, &a);
        tick(&[&a, &b]);
        done(&a, &r);
        tick(&[&a, &b]);
        done(&b, &r);
        if folded {
            let fold = merge_into(&b, &a);
            assert_eq!(fold["deduplicated"].as_array().map(Vec::len), Some(1));
            assert_eq!(ids(&b), ids(&a));
        }
        let of_b = ids(&b);
        undo(&a);
        settle(&a, &b);
        assert_eq!((ids(&a), ids(&b)), (of_b.clone(), of_b));
    }
}

#[test]
fn a_restore_brings_the_occurrence_back() {
    let Pair { a, b, o, .. } = both_have_the_next_one();
    let copy = b.store_export(&json!({})).unwrap();
    undo(&a);
    let mut tasks = copy["tasks"].as_array().unwrap().clone();
    tasks.retain(|t| t["id"] == json!(o));
    let restored = json!({ "tasks": tasks, "projects": copy["projects"] });
    a.store_import(&restored).unwrap();
    assert_eq!(ids(&a), [o]);
}

/// O as somebody can hand it to a plain import, which leaves its log and its
/// `_rev` as they were.
fn edited(row: &Value, how: &str) -> Value {
    let mut row = row.clone();
    let (pointer, value) = match how {
        "title" => ("/title", json!("Mine")),
        "status" => ("/status", json!("cancelled")),
        "priority" => ("/priority", json!("H")),
        "project" => ("/project", json!("Mine")),
        "due" => ("/due", json!("2099-05-05T00:00:00Z")),
        "scheduled" => ("/scheduled", json!("2099-01-01T00:00:00Z")),
        "wait" => ("/wait", json!("2099-01-01T00:00:00Z")),
        "estimate" => ("/estimate", json!("PT2H")),
        "recurrence" => ("/recurrence", json!("every week")),
        "remind" => ("/remind", json!("-1h")),
        "budget" => ("/budget_tokens", json!(5000)),
        "tags" => ("/tags", json!(["mine"])),
        "tracked" => ("/tracked_seconds", json!(1234)),
        "modified" => ("/modified", json!("2099-01-01T00:00:00Z")),
        "note" => ("/annotations/0/body", json!("Mine")),
        "no note" => ("/annotations", json!([])),
        "check passed" => ("/checks/0/state", json!("passed")),
        "evidence" => ("/checks/0/evidence", json!("Mine")),
        "check" => ("/checks/0/body", json!("Mine")),
        "no check" => ("/checks", json!([])),
        "tokens" => (
            "/tokens",
            json!([{ "id": "m-1", "tool": "t", "source": "self-report",
                     "confidence": "low", "input_tokens": 9,
                     "created": "2026-01-01T00:00:00Z" }]),
        ),
        "branch" => (
            "/git_refs",
            json!([{ "id": "g-1", "kind": "branch", "ref": "mine", "state": "open",
                     "created": "2026-01-01T00:00:00Z", "modified": "2026-01-01T00:00:00Z" }]),
        ),
        other => panic!("{other}"),
    };
    match row.pointer_mut(pointer) {
        Some(at) => *at = value,
        None => row[&pointer[1..]] = value,
    }
    row
}

const EDITS: [&str; 22] = [
    "title",
    "status",
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "recurrence",
    "remind",
    "budget",
    "tags",
    "tracked",
    "modified",
    "note",
    "no note",
    "check passed",
    "evidence",
    "check",
    "no check",
    "tokens",
    "branch",
];

/// Put O back into `e` with a plain import, and answer what that made of it.
fn restore(e: &Engine, row: &Value) -> Value {
    e.store_import(&json!({ "tasks": [row] })).unwrap();
    content(e, row["id"].as_str().unwrap())
}

/// The row without its `_rev`, which a merge raises when it writes.
fn content(e: &Engine, id: &str) -> Value {
    let mut row = exported_row(e, id);
    row.as_object_mut().unwrap().remove("_rev");
    row
}

/// Every store hears of the others, in one of two orders.
fn go_round([a, b, c]: [&Engine; 3], a_first: bool) {
    let round = match a_first {
        true => [(a, b), (b, a), (c, b), (a, c)],
        false => [(b, a), (a, b), (c, a), (b, c)],
    };
    for (into, from) in round {
        merge_into(into, from);
    }
}

/// A plain import puts other work under the same `_rev`, and its own event does
/// not travel, so the log says nothing of it: what O is has to say it.
#[test]
fn an_occurrence_with_other_content_stays_in_every_store() {
    for how in EDITS {
        for a_first in [true, false] {
            let Pair { a, b, o, .. } = both_have_the_next_one();
            let c = Engine::open_in_memory().unwrap();
            merge_into(&c, &a);
            let mine = restore(&b, &edited(&exported_row(&b, &o), how));
            assert_eq!(exported_row(&b, &o)["_rev"], json!(1), "{how}");
            undo(&a);
            // C holds O as it was made. At one `modified` it keeps that over B's,
            // lets it go, and takes B's as a new one the next time.
            for _ in 0..2 {
                go_round([&a, &b, &c], a_first);
            }
            settle(&a, &b);
            settle(&b, &c);
            for e in [&a, &b, &c] {
                assert_eq!(content(e, &o), mine, "{how}, a first: {a_first}");
            }
        }
    }
}

#[test]
fn a_restore_with_other_content_stays_after_the_next_merge() {
    for how in EDITS {
        let Pair { a, b, o, .. } = both_have_the_next_one();
        undo(&a);
        let mine = restore(&a, &edited(&exported_row(&b, &o), how));
        let nothing = json!({ "tasks": [], "merge": true });
        a.store_import(&nothing).unwrap();
        assert_eq!(content(&a, &o), mine, "{how}");
        merge_into(&b, &a);
        settle(&b, &a);
        for e in [&a, &b] {
            assert_eq!(content(e, &o), mine, "{how}");
        }
    }
}

/// A higher `_rev` is work as well, on the side the merge does not take too.
#[test]
fn an_occurrence_that_one_side_holds_at_a_higher_rev_stays() {
    for here in [true, false] {
        let Pair { a, b, o, .. } = both_have_the_next_one();
        undo(&a);
        let row = exported_row(&b, &o);
        let mut later = row.clone();
        later["_rev"] = json!(3);
        if here {
            restore(&b, &later);
        }
        // What a third store sends that knows of the undo and still has O.
        let mut doc = a.store_export(&json!({})).unwrap();
        let sent = if here { row } else { later };
        doc["tasks"].as_array_mut().unwrap().push(sent);
        doc["merge"] = json!(true);
        b.store_import(&doc).unwrap();
        assert_eq!(ids(&b), [o], "here: {here}");
    }
}

/// `undo` itself never comes to an O that an import changed: the import is what
/// happened last.
#[test]
fn a_local_undo_does_not_reach_past_an_edited_restore() {
    for how in EDITS {
        let Pair { a, b, o, .. } = both_have_the_next_one();
        restore(&a, &edited(&exported_row(&b, &o), how));
        let refused = revert(&a, &json!({})).unwrap_err();
        assert!(refused.message.contains("import"), "{}", refused.message);
        assert_eq!(ids(&a), [o], "{how}");
    }
}

/// Undo goes on past the completion, so R is no longer what it was when O was
/// made (D391). That says nothing about O.
#[test]
fn what_undo_took_back_on_the_task_does_not_keep_its_occurrence() {
    let ways = [
        ("task.modify", json!({ "set": { "title": "Not R" } })),
        (
            "task.modify",
            json!({ "set": { "due": "2099-03-01T00:00:00Z" } }),
        ),
        (
            "task.modify",
            json!({ "set": { "recurrence": "every week" } }),
        ),
        ("tag.add", json!({ "tags": ["home"] })),
        ("tag.remove", json!({ "tags": ["work"] })),
        ("annotation.add", json!({ "body": "The first word" })),
    ];
    for (method, mut params) in ways {
        for a_first in [true, false] {
            let (a, b, r) = both_have_a_bare_one();
            params["ref"] = json!(r);
            crate::dispatch(&a, method, &params).unwrap();
            done(&a, &r);
            merge_into(&b, &a);
            tick(&[&a, &b]);
            assert_eq!(ids(&b).len(), 1, "{method} {params}");
            undo(&a);
            undo(&a);
            gone_everywhere(&a, &b, a_first, &format!("{method} {params}"));
        }
    }
}

/// A task without a note gives its delivery note to the next occurrence, and
/// undo takes the note back in the same step.
#[test]
fn an_undone_delivery_note_leaves_with_the_occurrence() {
    for a_first in [true, false] {
        let (a, b, r) = both_have_a_bare_one();
        let done = json!({ "ref": r, "annotation": "The first word" });
        crate::dispatch(&a, "task.done", &done).unwrap();
        merge_into(&b, &a);
        tick(&[&a, &b]);
        undo(&a);
        gone_everywhere(&a, &b, a_first, "delivery note");
    }
}

/// What undo did not move on the task still shows other work on O.
#[test]
fn an_edit_of_another_part_keeps_the_occurrence_after_more_undos() {
    let (a, b, r) = both_have_a_bare_one();
    let title = json!({ "ref": r, "set": { "title": "Not R" } });
    crate::dispatch(&a, "task.modify", &title).unwrap();
    done(&a, &r);
    merge_into(&b, &a);
    tick(&[&a, &b]);
    let o = ids(&b).pop().unwrap();
    restore(&b, &edited(&exported_row(&b, &o), "tags"));
    undo(&a);
    undo(&a);
    settle(&a, &b);
    for e in [&a, &b] {
        assert_eq!(ids(e), std::slice::from_ref(&o));
    }
}

/// The other store can have the note, and nobody would tell it to drop it.
#[test]
fn an_occurrence_with_an_undone_note_does_not_go() {
    let (a, b, r) = both_have_a_bare_one();
    done(&a, &r);
    let o = ids(&a).pop().unwrap();
    let note = json!({ "ref": o, "body": "The first word" });
    a.annotation_add(&note).unwrap();
    merge_into(&b, &a);
    tick(&[&a, &b]);
    undo(&a);
    let refused = revert(&a, &json!({})).unwrap_err().message;
    let short = exported_row(&a, &o)["short_id"].clone();
    assert!(refused.contains(&format!("#{short}")), "{refused}");
    assert!(refused.contains("tasqx reopen 1"), "{refused}");
    settle(&a, &b);
    for e in [&a, &b] {
        assert_eq!(ids(e), std::slice::from_ref(&o));
        assert!(!e
            .store_export(&json!({}))
            .unwrap()
            .to_string()
            .contains("The first word"));
    }
}

/// Two stores with a repeating task that has one tag and no note.
fn both_have_a_bare_one() -> (Engine, Engine, String) {
    let (a, b) = (
        Engine::open_in_memory().unwrap(),
        Engine::open_in_memory().unwrap(),
    );
    let r = json!({
        "title": "R", "recurrence": "every day", "due": "2099-01-01T00:00:00Z", "tags": ["work"],
    });
    let r = a.task_add(&r).unwrap()["id"].as_str().unwrap().to_string();
    merge_into(&b, &a);
    tick(&[&a, &b]);
    (a, b, r)
}

fn gone_everywhere(a: &Engine, b: &Engine, a_first: bool, how: &str) {
    match a_first {
        true => settle(a, b),
        false => settle(b, a),
    }
    for e in [a, b] {
        assert_eq!(ids(e), Vec::<String>::new(), "{how}, a first: {a_first}");
        let all = e.store_export(&json!({})).unwrap().to_string();
        assert!(!all.contains("The first word"), "{how}: {all}");
    }
}
