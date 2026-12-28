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
        pair.sync(true);
        pair
    }

    /// Both directions, in either order, with later stamps after it.
    fn sync(&self, a_first: bool) {
        tick(&[&self.a, &self.b]);
        let (first, second) = if a_first {
            (&self.a, &self.b)
        } else {
            (&self.b, &self.a)
        };
        merge_into(second, first);
        merge_into(first, second);
        tick(&[&self.a, &self.b]);
    }

    fn note(&self, body: &str) {
        self.a
            .annotation_add(&json!({ "ref": self.task, "body": body }))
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

    fn live_notes(&self) -> Value {
        self.both(|row| {
            let notes = row["annotations"].as_array().into_iter().flatten();
            notes
                .map(|n| n["body"].clone())
                .filter(|body| body != "")
                .collect()
        })
    }
}

fn undo(e: &Engine) {
    revert(e, &json!({})).unwrap();
}

/// Runs `check` with the store of the undo merged first, and merged last.
fn both_directions(check: impl Fn(&Pair, bool)) {
    for a_first in [true, false] {
        check(&Pair::new(), a_first);
    }
}

#[test]
fn an_undone_note_goes_from_the_other_store_and_stays_away() {
    both_directions(|p, a_first| {
        p.note("stays");
        tick(&[&p.a, &p.b]);
        p.note("a mistake");
        p.sync(a_first);
        assert_eq!(p.live_notes(), json!(["stays", "a mistake"]));

        undo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(p.live_notes(), json!(["stays"]));
        }
        for store in [&p.a, &p.b] {
            let whole = store.store_export(&json!({})).unwrap().to_string();
            assert!(!whole.contains("a mistake"), "the text is still in a log");
        }
    });
}

/// The status in both stores, which must be the same.
fn status(p: &Pair) -> Value {
    p.both(|row| row["status"].clone())
}

/// D392: the other computer has the task, and somebody writes on it there
/// before the undo arrives. The task stays cancelled, also after another sync,
/// and what was written stays with it.
#[test]
fn an_undone_add_stays_cancelled_and_keeps_what_the_other_store_wrote() {
    both_directions(|p, a_first| {
        p.note("why");
        undo(&p.a);
        let there = json!({ "ref": p.task, "body": "from b" });
        p.b.annotation_add(&there).unwrap();
        undo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(status(p), json!("cancelled"));
            assert_eq!(p.live_notes(), json!(["from b"]));
        }
    });
}

/// Work that began there after the undo is the newest word on the task.
#[test]
fn an_undone_add_comes_back_when_somebody_starts_it_later() {
    both_directions(|p, a_first| {
        undo(&p.a);
        tick(&[&p.a, &p.b]);
        p.b.task_start(&json!({ "ref": p.task })).unwrap();
        p.sync(a_first);
        assert_eq!(status(p), json!("active"));
    });
}

/// The start reached the other computer, and its undo does so too: no clock
/// runs there and no time was counted. A note from there stays.
#[test]
fn an_undone_start_stops_in_the_other_store_and_counts_no_time() {
    both_directions(|p, a_first| {
        p.a.task_start(&json!({ "ref": p.task })).unwrap();
        p.sync(a_first);
        assert_eq!(status(p), json!("active"));
        let there = json!({ "ref": p.task, "body": "from b" });
        p.b.annotation_add(&there).unwrap();
        undo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(status(p), json!("pending"));
            // An export leaves a total of zero out.
            assert_eq!(p.both(|row| row["tracked_seconds"].clone()), Value::Null);
            assert_eq!(p.live_notes(), json!(["from b"]));
        }
    });
}

fn redo(e: &Engine) {
    crate::dispatch(e, "event.redo", &json!({})).unwrap();
}

/// D394: the other store keeps the old id removed, so the note comes back there
/// only as a new one.
#[test]
fn a_redone_note_comes_back_in_both_stores() {
    both_directions(|p, a_first| {
        p.note("wanted after all");
        p.sync(a_first);
        undo(&p.a);
        p.sync(a_first);
        assert_eq!(p.live_notes(), json!([]));
        redo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(p.live_notes(), json!(["wanted after all"]));
        }
    });
}

#[test]
fn a_redone_add_is_open_again_in_both_stores() {
    both_directions(|p, a_first| {
        undo(&p.a);
        p.sync(a_first);
        assert_eq!(status(p), json!("cancelled"));
        let there = json!({ "ref": p.task, "body": "from b" });
        p.b.annotation_add(&there).unwrap();
        redo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(status(p), json!("pending"));
            assert_eq!(p.live_notes(), json!(["from b"]));
        }
    });
}

/// What the other computer did with the task arrives without a step.
#[test]
fn an_add_that_was_taken_up_in_the_other_store_is_not_redone() {
    both_directions(|p, a_first| {
        undo(&p.a);
        p.sync(a_first);
        p.b.task_reopen(&json!({ "ref": p.task })).unwrap();
        p.b.task_done(&json!({ "ref": p.task })).unwrap();
        p.sync(a_first);
        let refused = crate::dispatch(&p.a, "event.redo", &json!({})).unwrap_err();
        assert!(refused.message.contains("a sync, an import"), "{refused:?}");
        assert_eq!(status(p), json!("done"));
    });
}

/// The first next occurrence went with the undo, in both stores. The redo makes
/// another one, and that is the only one.
#[test]
fn a_redone_completion_has_one_next_occurrence_in_both_stores() {
    both_directions(|p, a_first| {
        let weekly = json!({ "due": "2030-01-01", "recurrence": "weekly" });
        p.a.task_modify(&json!({ "ref": p.task, "set": weekly }))
            .unwrap();
        p.a.task_done(&json!({ "ref": p.task })).unwrap();
        p.sync(a_first);
        undo(&p.a);
        p.sync(a_first);
        redo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(status(p), json!("done"));
            for store in [&p.a, &p.b] {
                let open = store
                    .task_list(&json!({ "filter": "status:pending" }))
                    .unwrap();
                assert_eq!(open["tasks"].as_array().map(Vec::len), Some(1), "{open}");
            }
        }
    });
}
