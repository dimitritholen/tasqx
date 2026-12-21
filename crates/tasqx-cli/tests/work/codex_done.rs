//! A `done` typed inside a codex session carries that session, when it is
//! certain which one it is.

use super::support::{dir_home, done_sh, rollout_sh, start_sessions, Store, CODEX_ID};
use crate::common;
use serde_json::Value;
use std::path::Path;
use std::process::Output;

/// The payload of the task's `done` event.
fn done_payload(s: &Store, r: &str) -> Value {
    let log: Value =
        serde_json::from_str(&s.event_list(&format!(r#"{{"ref":"{r}","limit":500}}"#))).unwrap();
    log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == "done")
        .unwrap_or_else(|| panic!("no done event: {log}"))["payload"]
        .clone()
}

/// D256: the agent completes the task through its shell before codex exits.
/// The post-exit record would come too late for a done task, so the `done`
/// itself names codex and the id its trusted hook reported.
#[test]
fn a_done_inside_a_codex_session_carries_codex_and_its_hooked_id() {
    let s = Store::new("codex-done");
    s.seed();
    let tasqx = common::tasqx_exe();
    let json = format!(r#"{{"session_id":"{CODEX_ID}","hook_event_name":"SessionStart"}}"#);
    let then = format!("printf '%s' '{json}' | {tasqx} hook codex; {}", done_sh(&s));
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.task("1")["status"], "done", "{}", s.read("done.out"));
    let p = done_payload(&s, "1");
    assert_eq!(p["client"], "codex", "{p}");
    assert_eq!(p["session_id"], CODEX_ID, "{p}");
}

/// `tasqx done` as the agent's shell runs it, inside a codex work session on
/// task 1 whose sessions file holds `hooked`.
fn done_in_session(s: &Store, hooked: &str, args: &[&str]) -> Output {
    let uuid = s.task("1")["id"].as_str().unwrap().to_string();
    done_in_launch_of(s, &uuid, hooked, args)
}

/// [`done_in_session`] in a session launched on the task with `uuid`.
fn done_in_launch_of(s: &Store, uuid: &str, hooked: &str, args: &[&str]) -> Output {
    let file = s.dir.join("sessions");
    std::fs::write(&file, hooked).unwrap();
    s.tasqx()
        .env("TASQX_WORK_TASK", "1")
        .env("TASQX_WORK_TASK_UUID", uuid)
        .env("TASQX_WORK_SESSIONS", &file)
        .arg("done")
        .args(args)
        .output()
        .unwrap()
}

/// Untrusted hook and no rollout to match: the launch's session is unknown,
/// so nothing is added. A client alone would read every codex rollout in the
/// window, other projects' too: under-counting beats over-counting.
#[test]
fn a_done_inside_a_codex_session_without_a_known_session_adds_nothing() {
    let s = Store::new("codex-done-nohook");
    s.seed();
    let out = done_in_session(&s, "", &["1"]);
    assert!(out.status.success(), "{out:?}");
    let p = done_payload(&s, "1");
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");
}

/// D256: a short id is unique only in its store. A done of task 1 in a
/// different store, run inside a work session on task 1, gets nothing added.
#[test]
fn a_done_inside_a_codex_session_against_another_store_adds_nothing() {
    let launched = Store::new("codex-done-launched");
    launched.seed();
    let other = Store::new("codex-done-other");
    other.seed();
    let uuid = launched.task("1")["id"].as_str().unwrap().to_string();
    let out = done_in_launch_of(&other, &uuid, &format!("{CODEX_ID}\n"), &["1"]);
    assert!(out.status.success(), "{out:?}");
    let p = done_payload(&other, "1");
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");
}

/// Correlation the caller passed is never overridden, and a done of another
/// task inside the session gets nothing added.
#[test]
fn a_done_inside_a_codex_session_keeps_explicit_correlation_and_other_tasks_alone() {
    let s = Store::new("codex-done-explicit");
    s.seed();
    s.ok(&["add", "Something else"]);
    let hooked = format!("{CODEX_ID}\n");
    let out = done_in_session(
        &s,
        &hooked,
        &["1", "--client", "mine", "--session-id", "s1"],
    );
    assert!(out.status.success(), "{out:?}");
    let p = done_payload(&s, "1");
    assert_eq!(
        (&p["client"], &p["session_id"]),
        (&"mine".into(), &"s1".into()),
        "{p}"
    );

    let out = done_in_session(&s, &hooked, &["2"]);
    assert!(out.status.success(), "{out:?}");
    let p = done_payload(&s, "2");
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");
}

/// D256: correlation on the done would turn off D247's measure of every
/// session the task's starts named since its previous done. So a task that
/// an earlier Claude session worked on gets none added: the fallback still
/// sees that session, and the in-session codex part goes unmeasured.
#[test]
fn a_done_inside_codex_adds_nothing_when_an_earlier_session_worked_the_task() {
    let s = Store::new("codex-done-mixed");
    s.seed();
    s.ok(&["start", "1", "--client", "claude", "--session-id", "c1"]);
    s.ok(&["stop", "1"]);
    let tasqx = common::tasqx_exe();
    let json = format!(r#"{{"session_id":"{CODEX_ID}","hook_event_name":"SessionStart"}}"#);
    let then = format!("printf '%s' '{json}' | {tasqx} hook codex; {}", done_sh(&s));
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.task("1")["status"], "done", "{}", s.read("done.out"));
    let p = done_payload(&s, "1");
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");
    // The fallback's input: `c1` on a start since the previous done.
    assert!(start_sessions(&s)
        .iter()
        .any(|(sid, client)| sid == "c1" && client == "claude"));
}

/// A `tasqx work` run inside a codex work session does not hand the outer
/// session's file on: a claude child's `tasqx done` must not read as codex.
#[test]
fn a_nested_launch_does_not_inherit_the_codex_sessions_file() {
    let s = Store::new("nested");
    s.seed();
    s.fake_agent("claude", 0);
    let out = s
        .tasqx()
        .env("TASQX_WORK_SESSIONS", s.dir.join("outer.sessions"))
        .args(["work", "1", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.env_of("claude", "TASQX_WORK_SESSIONS"), "");
}

/// A session before the task's previous done was banked by that done: it is
/// not "earlier" for this one, and the codex correlation is added.
#[test]
fn a_session_before_the_previous_done_does_not_hold_the_correlation_back() {
    let s = Store::new("codex-done-reopened");
    s.seed();
    s.ok(&["start", "1", "--client", "claude", "--session-id", "c1"]);
    s.ok(&["done", "1"]);
    s.ok(&["reopen", "1"]);
    let out = done_in_session(&s, &format!("{CODEX_ID}\n"), &["1"]);
    assert!(out.status.success(), "{out:?}");
    let log: Value = serde_json::from_str(&s.event_list(r#"{"ref":"1","limit":500}"#)).unwrap();
    let last_done = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == "done")
        .unwrap()["payload"]
        .clone();
    assert_eq!(last_done["client"], "codex", "{last_done}");
    assert_eq!(last_done["session_id"], CODEX_ID, "{last_done}");
}

/// Two distinct sessions hooked in one launch (a `/new` inside codex): a
/// done naming one would leave the other out, and naming codex alone would
/// read other projects' rollouts, so nothing is added. The same id hooked
/// twice (a resume) is still one session.
#[test]
fn a_done_after_two_hooked_sessions_adds_nothing() {
    let s = Store::new("codex-done-two");
    s.seed();
    s.ok(&["add", "Something else"]);
    let out = done_in_session(&s, &format!("{CODEX_ID}\nsecond\n"), &["1"]);
    assert!(out.status.success(), "{out:?}");
    let p = done_payload(&s, "1");
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");

    let file = s.dir.join("sessions");
    std::fs::write(&file, format!("{CODEX_ID}\n{CODEX_ID}\n")).unwrap();
    let out = s
        .tasqx()
        .env("TASQX_WORK_TASK", "2")
        .env("TASQX_WORK_TASK_UUID", s.task("2")["id"].as_str().unwrap())
        .env("TASQX_WORK_SESSIONS", &file)
        .args(["done", "2"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(done_payload(&s, "2")["session_id"], CODEX_ID);
}

/// A rollout as codex writes it, under the store's `$HOME/.codex`, started
/// in `cwd` at `ts`.
fn write_rollout(s: &Store, id: &str, cwd: &Path, ts: &str) {
    let day = dir_home(&s.dir).join(".codex/sessions/2026/10/28");
    std::fs::create_dir_all(&day).unwrap();
    let meta = serde_json::json!({
        "type": "session_meta",
        "payload": { "id": id, "cwd": cwd, "timestamp": ts },
    });
    std::fs::write(day.join(format!("rollout-{id}.jsonl")), format!("{meta}\n")).unwrap();
}

/// `tasqx done 1` inside a codex launch on task 1 whose hook wrote nothing,
/// launched in `launch_cwd` at `since`, run from another directory (the
/// agent may have changed it).
fn done_unhooked(s: &Store, launch_cwd: &Path, since: &str) -> Value {
    let file = s.dir.join("sessions");
    std::fs::write(&file, "").unwrap();
    let elsewhere = s.dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let out = s
        .tasqx()
        .current_dir(&elsewhere)
        .env("TASQX_WORK_TASK", "1")
        .env("TASQX_WORK_TASK_UUID", s.task("1")["id"].as_str().unwrap())
        .env("TASQX_WORK_SESSIONS", &file)
        .env("TASQX_WORK_CWD", launch_cwd)
        .env("TASQX_WORK_SINCE", since)
        .args(["done", "1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    done_payload(s, "1")
}

const SINCE: &str = "2020-01-01T10:00:00Z";

/// D256: an untrusted hook leaves the id to the rollout match the post-exit
/// step uses, run at done time with the launch's directory and start: one
/// match is the launch's session.
#[test]
fn an_unhooked_done_names_the_one_rollout_of_the_launch() {
    let s = Store::new("codex-done-rollout");
    s.seed();
    let launch = s.dir.join("project");
    std::fs::create_dir_all(&launch).unwrap();
    write_rollout(&s, CODEX_ID, &launch, "2020-01-01T10:00:01Z");
    // Another project's codex, and one started before the launch here.
    write_rollout(
        &s,
        "elsewhere",
        &s.dir.join("elsewhere"),
        "2020-01-01T10:00:02Z",
    );
    write_rollout(&s, "before", &launch, "2020-01-01T09:59:59Z");
    let p = done_unhooked(&s, &launch, SINCE);
    assert_eq!(p["client"], "codex", "{p}");
    assert_eq!(p["session_id"], CODEX_ID, "{p}");
}

/// Two rollouts of this launch's directory since it started: which one is
/// the launch's is unknown, so nothing is added.
#[test]
fn an_unhooked_done_with_two_matching_rollouts_adds_nothing() {
    let s = Store::new("codex-done-rollout-two");
    s.seed();
    let launch = s.dir.join("project");
    std::fs::create_dir_all(&launch).unwrap();
    write_rollout(&s, CODEX_ID, &launch, "2020-01-01T10:00:01Z");
    write_rollout(&s, "beside-it", &launch, "2020-01-01T10:00:02Z");
    let p = done_unhooked(&s, &launch, SINCE);
    assert!(p["client"].is_null() && p["session_id"].is_null(), "{p}");
}

/// A nested launch clears the launch directory and start too.
#[test]
fn a_nested_launch_does_not_inherit_the_launch_directory_or_start() {
    let s = Store::new("nested-cwd");
    s.seed();
    s.fake_agent("claude", 0);
    let out = s
        .tasqx()
        .env("TASQX_WORK_CWD", "/outer")
        .env("TASQX_WORK_SINCE", SINCE)
        .args(["work", "1", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.env_of("claude", "TASQX_WORK_CWD"), "");
    assert_eq!(s.env_of("claude", "TASQX_WORK_SINCE"), "");
}

/// End to end: an untrusted hook, the agent finishes the task before codex
/// exits, and `work` handed the done its launch directory and start, so the
/// done names the rollout codex wrote for this launch.
#[test]
fn an_unhooked_codex_session_finishing_its_task_names_its_rollout() {
    let s = Store::new("codex-done-unhooked-e2e");
    s.seed();
    let then = format!("{}; {}", rollout_sh(CODEX_ID), done_sh(&s));
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.task("1")["status"], "done", "{}", s.read("done.out"));
    let p = done_payload(&s, "1");
    assert_eq!(p["client"], "codex", "{p}");
    assert_eq!(p["session_id"], CODEX_ID, "{p}");
}

/// D256: the cycle boundary follows the store's append order. A previous
/// done synced in from a machine whose clock runs ahead sorts above this
/// cycle's Claude start by id; walked in id order, the boundary came first
/// and `c1` was missed, so the done named codex and turned off D247's
/// measure of `c1`.
#[test]
fn a_done_inside_codex_finds_an_earlier_session_past_a_done_whose_id_sorts_ahead() {
    let s = Store::new("codex-done-synced");
    s.seed();
    s.ok(&["done", "1"]);
    s.ok(&["reopen", "1"]);
    s.ok(&["start", "1", "--client", "claude", "--session-id", "c1"]);
    s.ok(&["stop", "1"]);
    let engine = tasqx_core::engine::Engine::open(s.db.to_str().unwrap()).unwrap();
    engine
        .conn()
        .execute(
            "UPDATE events SET id = 'ffffffff-ffff-7fff-bfff-ffffffffffff' WHERE op = 'done'",
            [],
        )
        .unwrap();
    drop(engine);

    let out = done_in_session(&s, &format!("{CODEX_ID}\n"), &["1"]);
    assert!(out.status.success(), "{out:?}");
    let log: Value =
        serde_json::from_str(&s.event_list(r#"{"ref":"1","limit":500,"order":"append"}"#)).unwrap();
    let last_done = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == "done")
        .unwrap()["payload"]
        .clone();
    assert!(
        last_done["client"].is_null() && last_done["session_id"].is_null(),
        "{last_done}"
    );
}

/// D256 with #4203: a task reopened and completed again in the same codex
/// session would name that session again, and a correlated done measures
/// from the task's earliest start, so the first cycle would count twice.
/// The second done adds nothing, nor does a third: it under-counts until
/// #4203.
#[test]
fn a_second_done_in_the_same_codex_session_adds_nothing() {
    let s = Store::new("codex-done-again");
    s.seed();
    let hooked = format!("{CODEX_ID}\n");
    let out = done_in_session(&s, &hooked, &["1"]);
    assert!(out.status.success(), "{out:?}");
    s.ok(&["reopen", "1"]);
    let out = done_in_session(&s, &hooked, &["1"]);
    assert!(out.status.success(), "{out:?}");
    s.ok(&["reopen", "1"]);
    let out = done_in_session(&s, &hooked, &["1"]);
    assert!(out.status.success(), "{out:?}");
    let log: Value =
        serde_json::from_str(&s.event_list(r#"{"ref":"1","limit":500,"order":"append"}"#)).unwrap();
    let dones: Vec<&Value> = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["op"] == "done")
        .map(|e| &e["payload"])
        .collect();
    assert_eq!(
        dones[2]["session_id"], CODEX_ID,
        "the first done: {dones:?}"
    );
    for later in &dones[..2] {
        assert!(
            later["client"].is_null() && later["session_id"].is_null(),
            "a later done: {dones:?}"
        );
    }
}
