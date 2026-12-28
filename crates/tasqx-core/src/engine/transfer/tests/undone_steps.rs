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

    fn set_tracked(&self, total: &str) {
        self.a
            .task_modify(&json!({ "ref": self.task, "set": { "tracked": total } }))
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

    fn live_notes(&self) -> Value {
        self.both(|row| {
            let notes = row["annotations"].as_array().into_iter().flatten();
            notes
                .map(|n| n["body"].clone())
                .filter(|body| body != "")
                .collect()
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

#[test]
fn an_undone_change_of_tracked_time_is_gone_from_both_stores() {
    both_directions(|p, a_first| {
        p.adjust(&p.a, "10m");
        p.sync(a_first);
        p.set_tracked("2h");
        p.sync(a_first);
        assert_eq!(p.tracked(), json!([7200, 0]));

        undo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(p.tracked(), json!([600, 600]));
        }
    });
}

/// A total set too low: the time comes back, and the count shows it as a
/// correction, which is the limit D389 names.
#[test]
fn an_undone_lower_total_comes_back_in_both_stores() {
    both_directions(|p, a_first| {
        p.adjust(&p.a, "2h");
        p.sync(a_first);
        p.set_tracked("10m");
        p.sync(a_first);

        undo(&p.a);
        for _ in 0..2 {
            p.sync(a_first);
            assert_eq!(p.tracked()[0], 7200);
        }
    });
}

/// Time the other store added while the undo was not there yet is its own.
#[test]
fn an_undone_change_of_tracked_time_keeps_what_the_other_store_added() {
    both_directions(|p, a_first| {
        p.set_tracked("2h");
        p.sync(a_first);
        p.adjust(&p.b, "5m");
        tick(&[&p.a, &p.b]);

        undo(&p.a);
        p.sync(a_first);
        assert_eq!(p.tracked()[0], 300);
    });
}
