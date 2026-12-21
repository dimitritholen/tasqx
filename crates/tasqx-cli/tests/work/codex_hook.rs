//! How a codex launch learns the id of the session codex opened.

use super::support::{
    assert_silent, dir_home, hook_as, hook_json, rollout_sh, start_sessions, stderr, Store,
    CODEX_ID,
};
use crate::common;
use serde_json::Value;
use std::path::Path;

/// The `-c` overrides after `developer_instructions`, one per line of argv.
fn codex_overrides(s: &Store) -> Vec<String> {
    let argv = s.read("codex.argv");
    let lines: Vec<&str> = argv.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("hooks."))
        .unwrap_or_else(|| panic!("no hooks override: {argv}"));
    assert_eq!(lines[at - 1], "-c", "{argv}");
    lines[at..]
        .iter()
        .filter(|l| **l != "-c")
        .map(|l| l.to_string())
        .collect()
}

/// D256: codex gets one constant hook command on SessionStart and
/// SessionEnd, byte-identical from run to run since codex trusts it by hash,
/// and never the trust bypass; `~/.codex` is not written.
#[test]
fn codex_gets_one_constant_hook_command_and_its_home_is_untouched() {
    let s = Store::new("codex-hooks");
    s.seed();
    s.fake_agent("codex", 0);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    // Codex started no session here, so there is no hook to hint about.
    assert!(!stderr(&out).contains("/hooks"), "{out:?}");
    let first = codex_overrides(&s);
    s.ok(&["work", "1", "--agent", "codex"]);
    assert_eq!(codex_overrides(&s), first, "the hook definition varied");
    assert_eq!(first.len(), 2, "{first:?}");
    for (event, line) in ["SessionStart", "SessionEnd"].iter().zip(&first) {
        // Codex parses `-c key=value` as TOML.
        let doc: toml_edit::DocumentMut = line.parse().expect("a TOML override");
        let groups = doc["hooks"][*event]
            .as_array()
            .unwrap_or_else(|| panic!("{line}"));
        let handler = groups.get(0).unwrap().as_inline_table().unwrap()["hooks"]
            .as_array()
            .unwrap()
            .get(0)
            .unwrap()
            .as_inline_table()
            .unwrap()
            .clone();
        assert_eq!(handler["type"].as_str(), Some("command"), "{line}");
        assert_eq!(
            handler["command"].as_str(),
            Some("tasqx hook codex"),
            "{line}"
        );
    }
    assert!(!s.read("codex.argv").contains("dangerously"));
    assert!(!dir_home(&s.dir).join(".codex").exists());
}

/// D256: a trusted hook tells tasqx codex's own session id on SessionStart,
/// and that id is recorded on a start of the task, where D247's fallback
/// finds the rollout by `session_meta.id`. No hint: the hook ran.
#[test]
fn a_trusted_codex_hook_records_codexs_own_session_id() {
    let s = Store::new("codex-trusted");
    s.seed();
    let tasqx = common::tasqx_exe();
    let json = format!(
        r#"{{"session_id":"{CODEX_ID}","hook_event_name":"SessionStart","cwd":"/x","transcript_path":null}}"#
    );
    // A rollout of another id beside it: the hook's word wins over a match.
    let then = format!(
        "printf '%s' '{json}' | {tasqx} hook codex; {}",
        rollout_sh("not-this-one")
    );
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!stderr(&out).contains("/hooks"), "{out:?}");
    let starts = start_sessions(&s);
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1], (CODEX_ID.to_string(), "codex".to_string()));
    let after = s.task("1");
    assert_eq!(after["status"], "pending", "{after}");
    assert!(after["claimed_by"].is_null(), "{after}");
    // Recording the id adds no time: the total is the work interval alone,
    // whatever second the bookkeeping start and stop landed in.
    let log: Value = serde_json::from_str(&s.event_list(r#"{"ref":"1","limit":500}"#)).unwrap();
    let mut stops: Vec<&Value> = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["op"] == "stop")
        .collect();
    stops.sort_by_key(|e| e["id"].as_str().map(str::to_string));
    assert_eq!(after["tracked"], stops[0]["payload"]["tracked"], "{after}");
    // The record file is gone with the context file.
    let sessions = s.env_of("codex", "TASQX_WORK_SESSIONS");
    assert!(
        !sessions.is_empty() && !Path::new(&sessions).exists(),
        "{sessions:?}"
    );
}

/// D256: an untrusted hook is skipped silently by codex. After it exits,
/// tasqx finds the rollout its launch wrote (this directory, started since
/// the launch) and records that id; and says once how to trust the hook.
#[test]
fn an_untrusted_codex_hook_falls_back_to_the_rollout_and_hints_once() {
    let s = Store::new("codex-untrusted");
    s.seed();
    // A clock the user started in their shell meanwhile keeps running: the
    // record after exit stops no other clock.
    s.ok(&["add", "Something else"]);
    let tasqx = common::tasqx_exe();
    let then = format!(
        "{tasqx} --no-daemon start 2 >/dev/null; {}",
        rollout_sh(CODEX_ID)
    );
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(s.task("2")["status"], "active");
    let err = stderr(&out);
    assert!(
        err.contains("/hooks") && err.contains("tasqx hook codex"),
        "{err}"
    );
    let starts = start_sessions(&s);
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1], (CODEX_ID.to_string(), "codex".to_string()));
    let after = s.task("1");
    assert_eq!(after["status"], "pending", "{after}");
    assert!(after["claimed_by"].is_null(), "{after}");

    // Next run: the earlier rollout started before this launch and is not
    // its session; the new one is. The hint is not repeated.
    let second = "01a17f60-0000-7000-8000-000000000002";
    s.fake_agent_then("codex", 0, &rollout_sh(second));
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!stderr(&out).contains("/hooks"), "{out:?}");
    let starts = start_sessions(&s);
    assert_eq!(starts.len(), 4, "{starts:?}");
    assert_eq!(starts[3].0, second);
}

/// Two codex sessions in this directory since the launch (another codex
/// running beside it): which one was the launch's is unknown, so neither is
/// recorded, and stderr says so.
#[test]
fn two_candidate_rollouts_record_neither() {
    let s = Store::new("codex-ambiguous");
    s.seed();
    let then = format!("{}; {}", rollout_sh(CODEX_ID), rollout_sh("beside-it"));
    s.fake_agent_then("codex", 0, &then);
    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(start_sessions(&s).len(), 1);
    assert!(stderr(&out).contains("2 codex sessions"), "{out:?}");
}

/// `tasqx hook codex`: on SessionStart, codex's id is appended to the file
/// `tasqx work` named; SessionEnd adds nothing; outside a work session or
/// without that file it is silent; a fault is a stderr line and exit 0.
#[test]
fn the_codex_hook_appends_its_session_and_never_breaks_the_agent() {
    let s = Store::new("hook-codex");
    s.seed();
    let before = s.events();
    let file = s.dir.join("sessions");
    std::fs::write(&file, "").unwrap();
    let f = file.to_str().unwrap();
    let env = [("TASQX_WORK_TASK", "1"), ("TASQX_WORK_SESSIONS", f)];
    let codex = |s: &Store, env: &[(&str, &str)], input: &str| hook_as(s, "codex", env, input);

    assert_silent(
        &s,
        &codex(&s, &env, &hook_json(CODEX_ID, "SessionStart")),
        before,
    );
    assert_silent(
        &s,
        &codex(&s, &env, &hook_json("ended", "SessionEnd")),
        before,
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{CODEX_ID}\n")
    );
    // Outside a work session, or with no file named, nothing is read.
    assert_silent(&s, &codex(&s, &[], "not json"), before);
    assert_silent(
        &s,
        &codex(
            &s,
            &[("TASQX_WORK_TASK", "1")],
            &hook_json("x", "SessionStart"),
        ),
        before,
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{CODEX_ID}\n")
    );

    // An empty id is a fault, and nothing is appended.
    let out = codex(
        &s,
        &env,
        r#"{"hook_event_name":"SessionStart","session_id":""}"#,
    );
    assert!(stderr(&out).contains("session_id"), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{CODEX_ID}\n")
    );

    // Faults: unreadable input, no session id, an unknown event, a file
    // that is gone (never created by the hook).
    std::fs::remove_file(&file).unwrap();
    for input in [
        "not json".to_string(),
        r#"{"hook_event_name":"SessionStart"}"#.to_string(),
        hook_json(CODEX_ID, "NoSuchEvent"),
        hook_json(CODEX_ID, "SessionStart"),
    ] {
        let out = codex(&s, &env, &input);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(
            stderr(&out).contains("tasqx hook codex"),
            "{input}: {out:?}"
        );
    }
    assert!(!file.exists(), "the hook created the file");
    assert_eq!(s.events(), before);
}

/// Outside a work session the hook exits without reading its input, by
/// design, so a write to it can find the pipe already closed. That is no
/// fault of the hook's: more input than a pipe holds makes it certain.
#[test]
fn a_hook_that_reads_no_input_is_silent_however_much_is_sent() {
    let s = Store::new("hook-unread");
    s.seed();
    let before = s.events();
    let input = "x".repeat(1 << 20);
    assert_silent(&s, &hook_as(&s, "codex", &[], &input), before);
}
