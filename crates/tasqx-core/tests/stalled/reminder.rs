//! What `task.next` and `tasqx_next` say about the stalled tasks, and to whom.

use super::*;

/// The reminder of a `tasqx_next` answer, empty when there is none.
fn reminder(server: &McpServer, args: Value) -> String {
    let text = text_of(&mcp_call(server, 1, "tasqx_next", args));
    let line = text.lines().find(|l| l.starts_with("No progress"));
    line.unwrap_or_default().to_string()
}

/// The rev a reminder shows for task `id`.
fn rev_shown(line: &str, id: i64) -> i64 {
    let about = line.split(&format!("#{id} ")).nth(1).expect("the task");
    let rev = about.split("rev ").nth(1).expect("its rev");
    let digits = rev.split(|c: char| !c.is_ascii_digit()).next();
    digits.and_then(|d| d.parse().ok()).expect("a number")
}

#[test]
fn next_names_three_at_most_and_puts_another_holders_tasks_last() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let held = add(&e, "held by another");
    start_claimed(&e, held, "agent-b");
    let mut own = Vec::new();
    for (n, title) in ["first", "second", "third"].into_iter().enumerate() {
        clock.set(&format!("2026-10-05T1{n}:00:00Z"));
        own.push(add(&e, title));
        start(&e, own[n]);
    }

    clock.set("2026-10-06T08:00:00Z");
    renew(&e, held, "agent-b");
    clock.set("2026-10-06T13:00:00Z");
    let stalled = next(&e, json!({}))["stalled"].clone();
    assert_eq!(stalled["total"], 4);
    let named: Vec<&Value> = stalled["tasks"].as_array().unwrap().iter().collect();
    assert_eq!(named.len(), 3);
    assert_eq!(
        *named[0],
        json!({ "short_id": own[0], "title": "first", "own": true,
                "stalled_since": "2026-10-05T10:00:00Z", "claimed_by": null,
                "started_by": "user", "_rev": 2 })
    );
    assert_eq!(named[2]["short_id"], own[2]);

    let scoped = next(&e, json!({ "filter": "title:held" }))["stalled"].clone();
    assert_eq!(scoped["total"], 1);
    assert_eq!(scoped["tasks"][0]["claimed_by"], "agent-b");
    assert_eq!(scoped["tasks"][0]["own"], false);
    let own = next(&e, json!({ "filter": "title:held", "actor": "agent-b" }));
    assert_eq!(own["stalled"]["tasks"][0]["claimed_by"], Value::Null);
    assert_eq!(own["stalled"]["tasks"][0]["own"], true);
}

#[test]
fn the_tool_answer_names_the_task_and_the_calls_that_settle_it() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "quiet");
    let server = McpServer::new(&e, Scope::Write);
    mcp_call(
        &server,
        9,
        "tasqx_start_task",
        json!({ "ref": id.to_string() }),
    );
    let before = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(!before.contains("No progress"), "{before}");

    clock.set(THURSDAY);
    let text = text_of(&mcp_call(&server, 2, "tasqx_next", json!({})));
    let line = text
        .lines()
        .find(|l| l.starts_with("No progress"))
        .unwrap_or_else(|| panic!("no line about it: {text}"));
    for word in [
        &format!("#{id} quiet (3 days, rev 2)"),
        "tasqx_complete_task",
        "tasqx_work",
        "tasqx_annotate_task",
    ] {
        assert!(line.contains(word), "{word}: {line}");
    }
}

#[test]
fn the_tool_answer_says_who_holds_a_task_and_asks_nothing_of_the_reader() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "theirs");
    start_claimed(&e, id, "agent-b");
    clock.set("2026-10-06T08:00:00Z");
    renew(&e, id, "agent-b");
    clock.set("2026-10-06T13:00:00Z");
    let server = McpServer::new(&e, Scope::Write);
    let text = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(text.contains("claimed by agent-b"), "{text}");
    assert!(!text.contains("tasqx_complete_task"), "{text}");
}

#[test]
fn the_tool_answer_counts_what_it_does_not_name() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    for n in 0..5 {
        start(&e, add_with(&e, &format!("task {n}"), json!({})));
    }
    clock.set(THURSDAY);
    let server = McpServer::new(&e, Scope::Write);
    let text = text_of(&mcp_call(&server, 1, "tasqx_next", json!({})));
    assert!(text.contains("2 more are stalled"), "{text}");
    assert!(text.contains("@stalled"), "{text}");
}

/// The reviewer's two cases: nobody holds a live claim, and the clock was
/// started by somebody the caller is not.
#[test]
fn a_clock_somebody_else_started_is_theirs_to_confirm_before_it_is_stopped() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let unclaimed = add(&e, "unclaimed");
    start_as(&e, unclaimed, "owner-unclaimed");
    let expired = add(&e, "expired");
    let claim = json!({ "ref": expired, "actor": "owner-expired", "claim": true, "lease": "1h", "keep": true });
    ok(&e, "task.start", claim);
    let nameless = add(&e, "nameless");
    start(&e, nameless);

    clock.set(THURSDAY);
    let server = McpServer::new(&e, Scope::Write);
    let line = reminder(&server, json!({ "actor": "reviewer" }));
    for named in [
        format!("#{unclaimed} unclaimed (3 days, rev 2, started by owner-unclaimed)"),
        format!("#{expired} expired (3 days, rev 3, started by owner-expired)"),
        format!("#{nameless} nameless (3 days, rev 2, started by user)"),
    ] {
        assert!(line.contains(&named), "{named}: {line}");
    }
    let confirm = line.find("confirm").expect("asks to confirm first");
    let call = line.find("tasqx_complete_task").expect("then the call");
    assert!(confirm < call, "{line}");
    assert!(!line.contains("Finish with"), "{line}");

    let stalled = next(&e, json!({ "actor": "owner-expired" }))["stalled"].clone();
    assert_eq!(stalled["tasks"][0]["short_id"], expired);
    assert_eq!(stalled["tasks"][0]["own"], true);
}

#[test]
fn advice_on_ones_own_claim_carries_the_actor_it_needs() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "mine");
    start_claimed(&e, id, "reviewer");
    clock.set("2026-10-06T08:00:00Z");
    renew(&e, id, "reviewer");
    clock.set("2026-10-06T13:00:00Z");

    let server = McpServer::new(&e, Scope::Write);
    let line = reminder(&server, json!({ "actor": "reviewer" }));
    let stop = "tasqx_work (action \"stop\", expected_rev: the rev shown, actor \"reviewer\")";
    assert!(line.contains(stop), "{line}");
    let done = "tasqx_complete_task (expected_rev: the rev shown, actor \"reviewer\")";
    assert!(line.contains(done), "{line}");

    let literally = json!({ "ref": id.to_string(), "action": "stop", "actor": "reviewer",
                            "expected_rev": rev_shown(&line, id) });
    let without = json!({ "ref": id.to_string(), "action": "stop" });
    let refused = mcp_call(&server, 2, "tasqx_work", without);
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    let stopped = mcp_call(&server, 3, "tasqx_work", literally);
    assert_ne!(stopped["result"]["isError"], true, "{stopped}");
    assert!(ids(&e, "status:active").is_empty());
}

/// The advice was read before somebody else restarted the clock. The rev it
/// names lets the guard of `task.stop` and `task.done` refuse it.
#[test]
fn saved_advice_does_not_close_a_clock_that_was_restarted() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let id = add(&e, "handed over");
    start_as(&e, id, "alice");
    clock.set(THURSDAY);
    let server = McpServer::new(&e, Scope::Write);
    let line = reminder(&server, json!({ "actor": "alice" }));
    assert!(line.contains("expected_rev"), "{line}");
    let rev = rev_shown(&line, id);

    ok(&e, "task.stop", json!({ "ref": id, "actor": "alice" }));
    clock.set("2026-10-08T10:00:00Z");
    start_as(&e, id, "bob");
    clock.set("2026-10-08T10:02:00Z");
    let saved = json!({ "ref": id.to_string(), "actor": "alice", "expected_rev": rev });
    let mut stop = saved.clone();
    stop["action"] = json!("stop");
    for (n, tool, args) in [(2, "tasqx_work", stop), (3, "tasqx_complete_task", saved)] {
        let refused = mcp_call(&server, n, tool, args);
        assert_eq!(refused["result"]["isError"], true, "{tool}: {refused}");
    }
    let row = &list(&e, "status:active")[0];
    assert_eq!(row["active_since"], "2026-10-08T10:00:00Z");
}

/// A task alice started and stopped and bob started again, as an export.
fn handed_over(clock: &Clock) -> Value {
    let e = engine();
    let id = add(&e, "imported");
    start_as(&e, id, "alice");
    clock.set("2026-10-05T10:00:00Z");
    ok(&e, "task.stop", json!({ "ref": id, "actor": "alice" }));
    clock.set("2026-10-05T11:00:00Z");
    start_as(&e, id, "bob");
    clock.set(THURSDAY);
    ok(&e, "store.export", json!({}))
}

#[test]
fn an_imported_clock_is_whoever_started_the_running_interval() {
    let clock = Clock::at(MONDAY);
    let mut doc = handed_over(&clock);
    let events = doc["events"].as_array_mut().expect("the log");
    events.reverse();
    for ev in events.iter_mut().filter(|ev| ev["op"] == "start") {
        if ev["payload"]["holder"] == "bob" {
            ev["payload"]["interval_started"] = json!("2026-10-05T13:00:00+02:00");
        }
    }
    let e = engine();
    ok(&e, "store.import", doc);

    let to_alice = next(&e, json!({ "actor": "alice", "resume": true }));
    assert_eq!(to_alice["active"][0]["held_by"], "bob");
    assert_eq!(to_alice["stalled"]["tasks"][0]["started_by"], "bob");
    assert_eq!(to_alice["stalled"]["tasks"][0]["own"], false);
    let to_bob = next(&e, json!({ "actor": "bob" }));
    assert_eq!(to_bob["stalled"]["tasks"][0]["own"], true);
    call(&e, "task.claim", json!({ "ref": 1, "actor": "alice" })).expect_err("bob's clock");
    ok(&e, "task.claim", json!({ "ref": 1, "actor": "bob" }));
}

#[test]
fn a_clock_whose_start_is_not_in_the_log_is_nobodys_to_stop() {
    let clock = Clock::at(MONDAY);
    let mut doc = handed_over(&clock);
    let mut older = doc.clone();
    doc.as_object_mut().expect("a document").remove("events");
    // Only alice's interval, which is not the one that runs.
    let first = |ev: &Value| ev["payload"]["holder"] != "bob";
    older["events"]
        .as_array_mut()
        .expect("the log")
        .retain(first);

    for (doc, held_by) in [(doc, Value::Null), (older, json!("alice"))] {
        let e = engine();
        ok(&e, "store.import", doc);
        for actor in ["user", "alice", "bob"] {
            let answer = next(&e, json!({ "actor": actor, "resume": true }));
            assert_eq!(answer["active"][0]["held_by"], held_by, "{actor}");
            let named = &answer["stalled"]["tasks"][0];
            assert_eq!(named["own"], false, "{actor}");
            assert_eq!(named["started_by"], Value::Null, "{actor}");
        }
        assert!(list(&e, "@stalled")[0].get("started_by").is_none());
        let server = McpServer::new(&e, Scope::Write);
        let line = reminder(&server, json!({ "actor": "user" }));
        assert!(line.contains("no record of who started it"), "{line}");
        assert!(!line.contains("Finish with"), "{line}");
    }
}

#[test]
fn each_kind_of_stalled_task_has_its_own_sentence() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    let held = add(&e, "held");
    start_claimed(&e, held, "agent-b");
    let loose = add(&e, "loose");
    start_as(&e, loose, "agent-c");
    clock.set("2026-10-05T10:00:00Z");
    let mine = add(&e, "mine");
    start_as(&e, mine, "me");
    clock.set("2026-10-06T08:00:00Z");
    renew(&e, held, "agent-b");

    clock.set("2026-10-06T13:00:00Z");
    let server = McpServer::new(&e, Scope::Write);
    let line = reminder(&server, json!({ "actor": "me" }));
    let sentences: Vec<&str> = line.split("No progress on ").skip(1).collect();
    assert_eq!(sentences.len(), 3, "{line}");
    let about = |n: usize, id: i64, says: &str, not: &str| {
        let s = sentences[n];
        assert!(s.starts_with(&format!("#{id} ")), "{line}");
        assert!(s.contains(says) && !s.contains(not), "{s}");
    };
    about(0, mine, "inish with tasqx_complete_task", "confirm");
    about(1, loose, "confirm", "inish with");
    about(2, held, "claimed by agent-b", "tasqx_");
    assert!(!sentences[2].contains("rev"), "{line}");
}

#[test]
fn the_reminder_counts_past_a_page_and_names_the_oldest() {
    let clock = Clock::at(THURSDAY);
    let e = engine();
    let many = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10001) \
                INSERT INTO tasks (id, short_id, title, status, active_since, created, modified) \
                SELECT 'task-' || i, i, 'task ' || i, 'active', \
                       CASE i WHEN 10001 THEN '2026-10-01T09:00:00Z' ELSE '2026-10-05T09:00:00Z' END, \
                       '2026-10-01T09:00:00Z', '2026-10-01T09:00:00Z' FROM n";
    e.conn().execute_batch(many).unwrap();
    let stalled = next(&e, json!({}))["stalled"].clone();
    assert_eq!(stalled["total"], 10_001);
    assert_eq!(stalled["tasks"][0]["short_id"], 10_001);
    drop(clock);
}

#[test]
fn an_archived_project_is_only_reminded_of_when_it_is_named() {
    let clock = Clock::at(MONDAY);
    let e = engine();
    ok(&e, "project.create", json!({ "name": "old" }));
    let id = add_with(&e, "shelved", json!({ "project": "old" }));
    start(&e, id);
    ok(&e, "project.archive", json!({ "name": "old" }));
    clock.set(THURSDAY);
    assert!(next(&e, json!({})).get("stalled").is_none());
    for named in [
        json!({ "project": "old" }),
        json!({ "filter": "project:old" }),
    ] {
        assert_eq!(next(&e, named)["stalled"]["tasks"][0]["short_id"], id);
    }
}
