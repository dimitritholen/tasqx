//! Which agent `work` starts, with what context, and when it refuses to.

use super::support::{stderr, Store};
use serde_json::Value;
use std::path::Path;

#[test]
fn work_claims_times_spawns_claude_with_its_context_and_cleans_up_after() {
    let s = Store::new("claude");
    s.seed();
    s.fake_agent("claude", 3);

    let out = s.run(&["work", "1", "--agent", "claude"]);
    // The child's exit code is the command's.
    assert_eq!(out.status.code(), Some(3), "{out:?}");

    let session = s.env_of("claude", "TASQX_WORK_SESSION");
    let context = s.env_of("claude", "TASQX_WORK_CONTEXT");
    assert_eq!(s.env_of("claude", "TASQX_WORK_TASK"), "1");
    assert_eq!(session.len(), 36, "a UUID: {session:?}");
    // The argv is one line per argument; the --settings JSON is one line.
    let argv: Vec<String> = s.read("claude.argv").lines().map(str::to_string).collect();
    assert_eq!(
        argv[..5],
        [
            "--session-id",
            session.as_str(),
            "--append-system-prompt-file",
            context.as_str(),
            "--settings",
        ],
    );
    assert_eq!(argv.len(), 6, "{argv:?}");
    // D248: per-session hooks, every one the same constant command.
    let settings: Value = serde_json::from_str(&argv[5]).expect("--settings is JSON");
    let hooks = settings["hooks"].as_object().expect("hooks");
    let events: Vec<&str> = hooks.keys().map(String::as_str).collect();
    assert_eq!(events, ["SessionEnd", "SessionStart"], "{settings}");
    for (event, groups) in hooks {
        assert_eq!(
            groups,
            &serde_json::json!([{ "hooks": [{ "type": "command", "command": "tasqx hook claude" }] }]),
            "{event}"
        );
    }
    // The user's own Claude settings are not touched.
    assert!(!s.dir.join("home").join(".claude").exists());

    // The start context: the brief, its checks and the project's ruling.
    let ctx = s.read("claude.context");
    assert!(ctx.contains("Fix the login redirect"), "{ctx}");
    assert!(ctx.contains("the redirect lands on /home"), "{ctx}");
    assert!(ctx.contains("Never log tokens"), "{ctx}");
    // D248: the D246 section, gist included, not a list of titles and ids.
    assert!(ctx.contains("Tokens stay out of every log line."), "{ctx}");
    assert!(!ctx.contains("add_check"), "{ctx}");

    // While the agent ran: claimed and timed.
    let during: Value = serde_json::from_str(&s.read("claude.during")).unwrap();
    assert_eq!(during["status"], "active", "{during}");
    assert!(
        during["claimed_by"]
            .as_str()
            .unwrap_or("")
            .starts_with("work:"),
        "{during}"
    );

    // After: the timer stopped, the claim released, the context file gone.
    let after = s.task("1");
    assert_eq!(after["status"], "pending", "{after}");
    assert!(after["claimed_by"].is_null(), "{after}");
    assert!(!Path::new(&context).exists(), "context file left behind");
    // Owner-only: the brief and the rulings are nobody else's to read.
    assert_eq!(s.read("claude.mode").trim(), "-rw-------");
    // In-process, the agent's own tasqx is pointed at this very store.
    assert_eq!(
        std::fs::canonicalize(s.env_of("claude", "TASQX_DB")).ok(),
        std::fs::canonicalize(&s.db).ok()
    );
    // ...and not at a socket this process did not route through, which may
    // serve another store.
    assert_eq!(
        s.env_of("claude", "TASQX_SOCK"),
        "",
        "an inherited socket leaked"
    );
    // Claude's id is the one `work` chose: no file for codex's (D256).
    assert_eq!(s.env_of("claude", "TASQX_WORK_SESSIONS"), "");

    // The session id and the client are on the start event: completion-time
    // attribution finds the session's transcript through them (D248).
    let log: Value = serde_json::from_str(&s.event_list(r#"{"ref":"1"}"#)).unwrap();
    let start = log["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == "start")
        .unwrap_or_else(|| panic!("no start event: {log}"));
    assert_eq!(start["payload"]["session_id"], session.as_str(), "{start}");
    assert_eq!(start["payload"]["client"], "claude", "{start}");
}

#[test]
fn work_hands_codex_its_context_as_a_toml_string() {
    let s = Store::new("codex");
    s.seed();
    s.fake_agent("codex", 0);

    let out = s.run(&["work", "1", "--agent", "codex"]);
    assert!(out.status.success(), "{out:?}");

    let argv = s.read("codex.argv");
    let mut lines = argv.lines();
    assert_eq!(lines.next(), Some("-c"), "{argv}");
    let rest: String = argv.split_once('\n').unwrap().1.to_string();
    // The hook overrides (D256) follow the context.
    let rest = rest
        .split_once("\n-c\nhooks.")
        .map_or(rest.as_str(), |(v, _)| v);
    let value = rest
        .strip_prefix("developer_instructions=")
        .unwrap_or_else(|| panic!("{argv}"));
    // Codex parses the value as TOML: it must come back as the very context.
    let doc: toml_edit::DocumentMut = format!("v = {}", value.trim_end_matches('\n'))
        .parse()
        .expect("a TOML value");
    let text = doc["v"].as_str().expect("a TOML string");
    assert!(text.contains("Fix the login redirect"), "{text}");
    assert!(text.contains("Never log tokens"), "{text}");
    assert_eq!(s.env_of("codex", "TASQX_WORK_TASK"), "1");
    assert_eq!(
        s.env_of("codex", "TASQX_WORK_TASK_UUID"),
        s.task("1")["id"].as_str().unwrap()
    );
    assert!(s.task("1")["claimed_by"].is_null());
}

#[test]
fn a_task_without_checks_tells_the_agent_to_ask_what_done_means() {
    let s = Store::new("nochecks");
    s.ok(&["add", "Something vague"]);
    s.fake_agent("claude", 0);
    let out = s.run(&["work", "1", "--agent", "claude"]);
    assert!(out.status.success(), "{out:?}");
    let ctx = s.read("claude.context");
    assert!(
        ctx.contains("tasqx_modify_task with action: \"add_check\""),
        "{ctx}"
    );
}

#[test]
fn one_installed_agent_launches_without_a_prompt_even_off_a_terminal() {
    let s = Store::new("one");
    s.seed();
    s.fake_agent("codex", 0);
    let out = s.run(&["work", "1"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!s.read("codex.argv").is_empty(), "codex never ran");
}

#[test]
fn the_remembered_agent_is_used_when_both_are_installed() {
    let s = Store::new("remembered");
    s.seed();
    s.fake_agent("claude", 0);
    s.fake_agent("codex", 0);
    s.ok(&["config", "set", "work.agent", "codex"]);
    let out = s.run(&["work", "1"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!s.read("codex.argv").is_empty(), "codex never ran");
    assert!(s.read("claude.argv").is_empty(), "claude ran");
}

#[test]
fn off_a_terminal_a_needed_prompt_is_refused_naming_the_flag_and_writes_nothing() {
    let s = Store::new("refuse");
    s.seed();
    s.fake_agent("claude", 0);
    s.fake_agent("codex", 0);
    let before = s.events();

    let out = s.run(&["work", "1"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr(&out).contains("--agent claude"), "{}", stderr(&out));

    let out = s.run(&["work", "--agent", "claude"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        stderr(&out).contains("tasqx work <ref>"),
        "{}",
        stderr(&out)
    );

    assert_eq!(s.events(), before, "a refusal wrote to the store");
    let t = s.task("1");
    assert_eq!(t["status"], "pending");
    assert!(t["claimed_by"].is_null());
    assert!(s.read("claude.argv").is_empty() && s.read("codex.argv").is_empty());
}

#[test]
fn a_refusal_before_any_store_exists_creates_none() {
    let s = Store::new("nostore");
    s.fake_agent("claude", 0);
    s.fake_agent("codex", 0);
    let out = s.run(&["work", "1"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(!s.db.exists(), "the refusal created a store");
}

#[test]
fn free_text_is_refused_rather_than_searched() {
    let s = Store::new("freetext");
    s.seed();
    s.fake_agent("claude", 0);
    let out = s.run(&["work", "login bug on mobile", "--agent", "claude"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr(&out).contains("tasqx add"), "{}", stderr(&out));
    assert!(s.read("claude.argv").is_empty());
}

#[test]
fn no_agent_installed_names_both() {
    let s = Store::new("none");
    s.seed();
    let out = s.run(&["work", "1"]);
    assert!(!out.status.success(), "{out:?}");
    let err = stderr(&out);
    assert!(err.contains("claude") && err.contains("codex"), "{err}");
}

/// `--json` is a declared carve-out: the agent owns stdout, so nothing is
/// appended after what it printed, and stderr says why.
#[test]
fn json_leaves_stdout_to_the_agent() {
    let s = Store::new("json");
    s.seed();
    s.fake_agent_then("claude", 0, "echo agent-output");
    let out = s.run(&["--json", "work", "1", "--agent", "claude"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "agent-output\n");
    assert!(
        stderr(&out).contains("`work` does not honour --json"),
        "{}",
        stderr(&out)
    );
}

/// A relative TASQX_DB reaches the agent made absolute: an agent that runs
/// `cd subdir && tasqx …` must still open this store, not a new one there.
#[test]
fn a_relative_store_path_reaches_the_agent_absolute() {
    let s = Store::new("relative");
    s.seed();
    s.fake_agent("claude", 0);
    let out = s
        .tasqx()
        .current_dir(&s.dir)
        .env("TASQX_DB", "tasks.db")
        .args(["work", "1", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let told = s.env_of("claude", "TASQX_DB");
    assert!(Path::new(&told).is_absolute(), "{told:?}");
    assert_eq!(
        std::fs::canonicalize(&told).ok(),
        std::fs::canonicalize(&s.db).ok()
    );
}

/// An empty `PATH` entry names nothing (D316, D326): an agent in the
/// directory `work` was started in, such as a project's own `claude`, is not
/// on `PATH` because of a stray separator, and so it never runs.
#[test]
fn an_empty_path_entry_offers_no_agent_from_the_current_directory() {
    let s = Store::new("emptyentry");
    s.seed();
    s.fake_agent("claude", 0);
    let here = s.dir.join("checkout");
    std::fs::create_dir_all(&here).unwrap();
    std::fs::rename(s.bin.join("claude"), here.join("claude")).unwrap();
    let bin = s.bin.display();
    for path in [
        format!("{bin}:/usr/bin:/bin:"),
        format!(":{bin}:/usr/bin:/bin"),
        format!("{bin}::/usr/bin:/bin"),
    ] {
        let out = s
            .tasqx()
            .current_dir(&here)
            .env("PATH", &path)
            .args(["work", "1"])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{path}: {out:?}");
        assert!(stderr(&out).contains("neither"), "{path}: {out:?}");
        assert!(s.read("claude.argv").is_empty(), "{path}: claude ran");
    }
}

/// `work` decides how the agent is found, not what the agent finds: it gets
/// the `PATH` `work` was given, empty entry included (D343).
#[test]
fn the_agent_gets_the_path_work_was_given() {
    let s = Store::new("childpath");
    s.seed();
    let seen = s.dir.join("claude.path");
    s.fake_agent_then(
        "claude",
        0,
        &format!("printf '%s' \"$PATH\" > {}", seen.display()),
    );
    let path = format!("{}:/usr/bin:/bin:", s.bin.display());
    let out = s
        .tasqx()
        .env("PATH", &path)
        .args(["work", "1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), path);
}

/// A relative `TMPDIR` still gives the agent an absolute context file, in
/// `TASQX_WORK_CONTEXT` and on Claude's command line alike: an agent that
/// changes directory must still reach it (D347).
#[test]
fn a_relative_temp_folder_reaches_the_agent_as_an_absolute_context_file() {
    let s = Store::new("reltemp");
    s.seed();
    std::fs::create_dir_all(s.dir.join("temp")).unwrap();
    s.fake_agent("claude", 0);
    let out = s
        .tasqx()
        .current_dir(&s.dir)
        .env("TMPDIR", "temp")
        .args(["work", "1", "--agent", "claude"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let told = s.env_of("claude", "TASQX_WORK_CONTEXT");
    assert!(Path::new(&told).is_absolute(), "{told:?}");
    // The same folder, however it is spelled: on macOS the temp folder sits
    // under /var, a link to /private/var, and the working directory the path
    // was made absolute against reads /private/var.
    let folder = Path::new(&told).parent().unwrap();
    assert_eq!(
        std::fs::canonicalize(folder).ok(),
        std::fs::canonicalize(s.dir.join("temp")).ok(),
        "{told}"
    );
    let argv = s.read("claude.argv");
    assert!(argv.lines().any(|a| a == told), "{argv}");
    assert!(!s.read("claude.context").is_empty());
}
