//! D392: `undo` of an `add` cancels the task, and of a `start` turns its clock off.

mod common;

use common::{add, call, engine, ok};
use serde_json::{json, Value};
use tasqx_core::{handle_envelope, ApiError, Engine};

fn undo(e: &Engine) -> Result<Value, ApiError> {
    call(e, "event.revert", json!({}))
}

/// Why `undo` refuses, after a check that `undo --list` says the same.
fn refused(e: &Engine, step: i64) -> String {
    let listed = ok(e, "event.steps", json!({}));
    let mut rows = listed["steps"].as_array().expect("steps").iter();
    let row = rows.find(|row| row["step"] == step).expect("the step");
    assert_eq!(row["state"], "refused", "{row}");
    let error = call(e, "event.revert", json!({ "step": step })).expect_err("refused");
    error.message
}

fn as_agent(e: &Engine, method: &str, params: Value) {
    let call = json!({ "tasqx": "1", "method": method, "params": params, "actor": "bot" });
    let answer = handle_envelope(e, &call.to_string());
    assert_eq!(answer["ok"], true, "{answer}");
}

fn last(e: &Engine) -> i64 {
    let steps = ok(e, "event.steps", json!({ "limit": 1 }));
    steps["steps"][0]["step"].as_i64().expect("a step")
}

fn get(e: &Engine, n: i64) -> Value {
    ok(e, "task.get", json!({ "ref": n }))
}

/// The whole call is one change, and a `reopen` gives the task back with all it
/// was made with.
#[test]
fn an_undone_add_is_cancelled_and_a_reopen_gives_it_back_whole() {
    let e = engine();
    add(&e, "blocker");
    let whole = json!({
        "title": "a mistake", "tags": ["x"], "checks": ["even coat"], "depends_on": [1],
        "annotation": "why it was made",
    });
    ok(&e, "task.add", whole);
    let before = get(&e, 2);
    let listed = ok(&e, "event.steps", json!({ "limit": 1 }));
    assert_eq!(listed["steps"][0]["state"], "undoable", "{listed}");
    let answer = undo(&e).expect("the add");
    assert_eq!(answer["changes"].as_array().map(Vec::len), Some(1));
    assert_eq!(answer["restored"], json!({ "status": "cancelled" }));
    assert_eq!(get(&e, 2)["status"], "cancelled");
    let next = ok(&e, "task.add", json!({ "title": "next" }));
    assert_eq!(next["short_id"], 3, "the number is not given out again");

    ok(&e, "task.reopen", json!({ "ref": 2 }));
    let after = get(&e, 2);
    for kept in "status tags checks depends_on annotations project".split(' ') {
        assert_eq!(after[kept], before[kept], "{kept}");
    }
    assert_eq!(after["annotations"][0]["body"], "why it was made");
}

/// Your own later step comes first; what an agent wrote on the task stays on it.
#[test]
fn an_add_waits_for_your_own_later_step_and_not_for_a_note_of_an_agent() {
    let e = engine();
    add(&e, "one");
    let added = last(&e);
    ok(&e, "tag.add", json!({ "ref": 1, "tags": ["x"] }));
    let tagged = last(&e);
    let why = refused(&e, added);
    assert!(
        why.contains(&format!("step {tagged}")) && why.contains("#1"),
        "{why}"
    );
    undo(&e).expect("the tag");
    as_agent(
        &e,
        "annotation.add",
        json!({ "ref": 1, "body": "read this" }),
    );
    undo(&e).expect("the add");
    let task = get(&e, 1);
    assert_eq!(task["status"], "cancelled");
    assert_eq!(task["annotations"][0]["body"], "read this");
}

/// Tokens that you counted yourself are such a step too: the task did cost them.
#[test]
fn an_add_waits_for_your_own_token_count() {
    let e = engine();
    add(&e, "one");
    let added = last(&e);
    let mut count = json!({ "ref": 1, "input_tokens": 9, "tool": "t", "confidence": "low" });
    count["source"] = json!("self-report");
    ok(&e, "token.add", count);
    let why = refused(&e, added);
    assert!(why.contains("`token.add`"), "{why}");
}

/// A cancel would be wrong while somebody else works on the task, claims it,
/// took it out of triage, or waits on it. What is named can be taken back.
#[test]
fn an_add_that_somebody_else_counts_on_is_refused() {
    let by_bot: [(&str, Value, &str); 4] = [
        ("task.start", json!({ "ref": 1 }), "bot's clock"),
        ("task.claim", json!({ "ref": 1 }), "claimed by bot"),
        (
            "task.triage",
            json!({ "action": "accept", "ref": 1 }),
            "accepted",
        ),
        ("task.cancel", json!({ "ref": 1 }), "cancelled"),
    ];
    for (method, params, says) in by_bot {
        let e = engine();
        let triage = method == "task.triage";
        let status = if triage { "triage" } else { "pending" };
        ok(&e, "task.add", json!({ "title": "one", "status": status }));
        let added = last(&e);
        let mut params = params;
        if !triage {
            params["actor"] = json!("bot");
        }
        as_agent(&e, method, params);
        let why = refused(&e, added);
        assert!(why.contains(says) && why.contains("#1"), "{method}: {why}");
    }

    let e = engine();
    add(&e, "one");
    let added = last(&e);
    add(&e, "two");
    ok(&e, "dependency.add", json!({ "ref": 2, "depends_on": 1 }));
    let why = refused(&e, added);
    assert!(why.contains("`tasqx undep 2 1`"), "{why}");
    ok(
        &e,
        "dependency.remove",
        json!({ "ref": 2, "depends_on": 1 }),
    );
    call(&e, "event.revert", json!({ "step": added })).expect("nothing waits on it");
}

/// The task was a mistake, so nobody closed work.
#[test]
fn an_undone_add_is_no_closed_task_in_a_report() {
    let e = engine();
    add(&e, "one");
    undo(&e).expect("the add");
    let outcomes = ok(&e, "report.outcomes", json!({}));
    assert_eq!(outcomes["groups"], json!([]), "{outcomes}");
    ok(&e, "task.reopen", json!({ "ref": 1 }));
    ok(&e, "task.cancel", json!({ "ref": 1 }));
    let outcomes = ok(&e, "report.outcomes", json!({}));
    assert_eq!(outcomes["groups"][0]["closed"], 1, "{outcomes}");
}

/// The clock counts nothing, and the timer the start had stopped runs on from
/// where it began.
#[test]
fn an_undone_start_counts_no_time_and_runs_the_other_timer_again() {
    let e = engine();
    add(&e, "one");
    add(&e, "two");
    ok(&e, "task.start", json!({ "ref": 1 }));
    let began = get(&e, 1)["active_since"].clone();
    ok(&e, "task.start", json!({ "ref": 2 }));
    undo(&e).expect("the start");
    let two = get(&e, 2);
    assert_eq!(two["status"], "pending");
    assert_eq!(two["tracked"], "PT0S");
    let one = get(&e, 1);
    assert_eq!(one["status"], "active");
    assert_eq!(one["active_since"], began);
}

/// Since the start, its timer's holder began another one. Running the first one
/// again would give one person two.
#[test]
fn a_start_is_refused_when_its_undo_would_give_two_timers() {
    let e = engine();
    for title in ["one", "two", "three"] {
        add(&e, title);
    }
    ok(&e, "task.start", json!({ "ref": 1 }));
    ok(&e, "task.start", json!({ "ref": 2 }));
    let second = last(&e);
    ok(&e, "task.start", json!({ "ref": 3, "keep": true }));
    let why = refused(&e, second);
    assert!(why.contains("#3 is running") && why.contains("#1"), "{why}");
    assert_eq!(get(&e, 2)["status"], "active", "nothing was changed");
    undo(&e).expect("the third start");
    undo(&e).expect("and then the second");
    assert_eq!(get(&e, 1)["status"], "active");
}

/// A report counts what was picked up and dropped. An undone start is neither
/// work nor time.
#[test]
fn a_report_does_not_count_an_undone_start() {
    let e = engine();
    add(&e, "one");
    ok(&e, "task.start", json!({ "ref": 1 }));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    undo(&e).expect("the start");
    let since =
        json!({ "since": "2020-01-01", "group_by": "project", "metrics": ["tracked_total"] });
    let summary = ok(&e, "report.summary", since);
    assert_eq!(summary["groups"][0]["tracked_total"], "PT0S", "{summary}");

    ok(&e, "task.cancel", json!({ "ref": 1 }));
    let outcomes = ok(&e, "report.outcomes", json!({}));
    let dropped = &outcomes["groups"][0]["abandonment"];
    assert_eq!(dropped["refs"], json!([]), "{outcomes}");
}

/// Others may have read a claim already, so no undo changes one: not when the
/// start took it, renewed it, took it over or ended somebody else's.
#[test]
fn a_start_that_changed_a_claim_is_refused_and_says_what_to_run() {
    let (claim, release) = (
        "`tasqx claim 1 --holder bot`",
        "`tasqx release 1 --holder bot`",
    );
    let bot = json!({ "ref": 1, "actor": "bot" });
    let claiming = json!({ "ref": 1, "actor": "bot", "claim": true });
    let forcing = json!({ "ref": 1, "force_claim": true });
    for (lease, start, says, how) in [
        (None, claiming, "(`renew`)", release),
        (Some("10m"), bot, "(`renew`)", release),
        (Some("4h"), forcing, "(`release`)", claim),
    ] {
        let e = engine();
        add(&e, "one");
        if let Some(lease) = lease {
            let held = json!({ "ref": 1, "actor": "bot", "lease": lease });
            ok(&e, "task.claim", held);
        }
        ok(&e, "task.start", start);
        let stands = || {
            let task = get(&e, 1);
            ["_rev", "status", "claimed_by", "claim_expires"].map(|key| task[key].clone())
        };
        let before = stands();
        let why = refused(&e, last(&e));
        for part in ["the claim of bot on #1", says, how, "`tasqx stop 1"] {
            assert!(why.contains(part), "{part}: {why}");
        }
        assert_eq!(stands(), before, "nothing was changed");
    }
}

/// A lease that is long enough is left alone by the start, and so by its undo.
#[test]
fn a_start_under_a_claim_it_did_not_change_goes_back() {
    let e = engine();
    add(&e, "one");
    let held = json!({ "ref": 1, "actor": "bot", "lease": "4h" });
    ok(&e, "task.claim", held);
    let before = get(&e, 1)["claim_expires"].clone();
    ok(&e, "task.start", json!({ "ref": 1, "actor": "bot" }));
    undo(&e).expect("the start");
    let after = get(&e, 1);
    assert_eq!(after["status"], "pending");
    assert_eq!(after["claimed_by"], "bot");
    assert_eq!(after["claim_expires"], before);
}

/// The timer that runs again is of whoever began it, not of a later start that
/// was undone. Read from that one, `a` would get two.
#[test]
fn a_timer_that_runs_again_is_of_the_holder_who_began_it() {
    let e = engine();
    add(&e, "one");
    add(&e, "two");
    let by = |n: i64, holder: &str| json!({ "ref": n, "holder": holder, "keep": true });
    ok(&e, "task.start", by(1, "a"));
    std::thread::sleep(std::time::Duration::from_millis(5));
    ok(&e, "task.stop", json!({ "ref": 1 }));
    let stopped = last(&e);
    ok(&e, "task.start", by(1, "b"));
    undo(&e).expect("the start of b");
    ok(&e, "task.start", by(2, "a"));
    let why = refused(&e, stopped);
    assert!(why.contains("#2 is running on a's clock"), "{why}");
}

/// The other computer may have the start already. Without the occurrence here,
/// nothing tells it that the start was undone, and it sends the task back running.
#[test]
fn a_next_occurrence_with_an_undone_start_is_not_removed() {
    let e = engine();
    let weekly = json!({ "title": "water", "due": "2030-01-01", "recurrence": "weekly" });
    ok(&e, "task.add", weekly);
    ok(&e, "task.done", json!({ "ref": 1 }));
    let done = last(&e);
    ok(&e, "task.start", json!({ "ref": 2 }));
    undo(&e).expect("the start");
    let why = refused(&e, done);
    assert!(why.contains("#2 had a start that was undone"), "{why}");
}

/// The stop beside an undone start ends no interval, so one that runs on over
/// it counts whole.
#[test]
fn a_report_counts_an_interval_that_runs_on_over_an_undone_start() {
    let e = engine();
    add(&e, "one");
    let on = json!({ "ref": 1 });
    ok(&e, "task.start", on.clone());
    ok(&e, "task.stop", on.clone());
    ok(&e, "task.start", on.clone());
    undo(&e).expect("the second start");
    undo(&e).expect("the first stop");
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let since =
        json!({ "since": "2020-01-01", "group_by": "project", "metrics": ["tracked_total"] });
    let summary = ok(&e, "report.summary", since);
    assert_ne!(summary["groups"][0]["tracked_total"], "PT0S", "{summary}");
}

/// A timer runs on a task that waits, so it can run there again, and a task that
/// waits is in the backlog again when its own start is undone.
#[test]
fn a_task_that_waits_gets_its_timer_back() {
    let e = engine();
    add(&e, "one");
    add(&e, "two");
    ok(&e, "task.start", json!({ "ref": 1 }));
    let wait = json!({ "ref": 1, "set": { "wait": "tomorrow" } });
    ok(&e, "task.modify", wait);
    ok(&e, "task.start", json!({ "ref": 2 }));
    undo(&e).expect("the start of two");
    assert_eq!(get(&e, 1)["status"], "active");
}

#[test]
fn an_undone_start_of_a_task_that_waits_by_now_says_backlog() {
    let e = engine();
    add(&e, "one");
    ok(&e, "task.start", json!({ "ref": 1 }));
    let start = last(&e);
    let wait = json!({ "ref": 1, "set": { "wait": "tomorrow" } });
    ok(&e, "task.modify", wait);
    let answer = call(&e, "event.revert", json!({ "step": start })).expect("the start");
    assert_eq!(answer["restored"]["status"], "backlog");
    assert_eq!(get(&e, 1)["status"], "backlog");
}

/// The sentence names the holder as they are; only a command must be one that a
/// shell reads.
#[test]
fn the_refusal_names_a_holder_with_a_space() {
    let e = engine();
    add(&e, "one");
    ok(
        &e,
        "task.start",
        json!({ "ref": 1, "actor": "day bot", "claim": true }),
    );
    let why = refused(&e, last(&e));
    assert!(why.contains("the claim of day bot on #1"), "{why}");
    assert!(why.contains("--holder <holder>`"), "{why}");
}
