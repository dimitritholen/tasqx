//! Archiving a project and bringing it back.

use super::support::{bin, fresh_config_dir};

/// #53 — the CLI `archive` verb, end to end through the real binary.
///
/// `project.archive` shipped with the engine and was reachable over the JSON API
/// and MCP, and from the terminal not at all: D22 wrote the rule down ("archiving
/// the current default clears it") together with the sentence "there is no CLI
/// `archive` verb today … when one lands it renders `default_cleared`". This is
/// that verb, and the assertion is deliberately about the terminal rather than
/// the engine — the engine half is pinned in the core suite. What only the binary
/// can show is the exit code a script branches on, the words the user reads, and
/// whether the default really moved underneath them.
///
/// The default-clearing branch is the whole reason the verb needs copy. A `tasqx
/// archive work` that printed nothing but "Project work archived" would change
/// where every later bare `tasqx add` lands with nobody told — this project's
/// recurring failure, arriving through the one verb that had no terminal.
#[test]
fn archive_retires_a_project_and_says_when_it_cleared_the_default() {
    let dir = fresh_config_dir("archiveverb");
    let run = |args: &[&str]| {
        bin("archiveverb", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    // `work` is created first, so it is the store's default (D21).
    ok(&["init", "work"]);
    ok(&["init", "side"]);
    ok(&["add", "keep this", "--project", "side"]);

    // Archiving a NON-default project leaves the default alone — and says so,
    // rather than saying nothing: silence is also what the cleared case would
    // print if the field were dropped.
    let quiet = ok(&["archive", "side"]);
    assert!(quiet.contains("side"), "must name the project: {quiet}");
    assert!(
        quiet.contains("unchanged"),
        "the untouched default must be stated, not implied: {quiet}"
    );
    let listed = ok(&["--json", "projects"]);
    assert!(
        !listed.contains("side"),
        "an archived project must drop out of `projects`: {listed}"
    );
    let all = ok(&["--json", "projects", "--all"]);
    assert!(
        all.contains("side"),
        "`--all` must still show it — archiving is a shelf, not a delete: {all}"
    );
    // The tasks are untouched: still there, still in the project. Read as JSON
    // rather than as a substring, because `--json` pretty-prints and a
    // hand-spelled `"project":"side"` would be a test that passes on the
    // formatter rather than on the value.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "1"])).expect("show --json");
    assert_eq!(
        shown["project"], "side",
        "archiving a project must not touch its tasks: {shown}"
    );

    // D22, the loud half: archiving the CURRENT default clears the default.
    let loud = ok(&["archive", "work"]);
    assert!(
        !loud.contains("unchanged"),
        "the default was cleared and the line says it was not: {loud}"
    );
    assert!(
        loud.contains("default project"),
        "the default moved and the line does not say so: {loud}"
    );
    assert!(
        loud.contains("tasqx use"),
        "must name the way to point the default somewhere again: {loud}"
    );

    // And the outcome the user actually gets: a bare `add` is now projectless,
    // the same state a fresh store is in.
    //
    // What this does NOT prove, stated plainly, because it was measured rather
    // than assumed: it does not prove the ARCHIVE cleared the key. Deleting
    // `clear_config` from `project_archive` leaves this assertion green, because
    // every CLI command opens the store afresh and D23(b)'s stale-default repair
    // (`storage/config.rs::repair_stale_default_project`) deletes a default naming an
    // archived project on the way in. The two mechanisms are indistinguishable
    // from a process boundary. The engine half is pinned inside one Engine by
    // `archiving_the_default_project_clears_the_default_and_reports_it` in the
    // core suite, which does redden for that mutation.
    ok(&["add", "homeless"]);
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "2"])).expect("show --json");
    assert_eq!(
        shown["project"],
        serde_json::Value::Null,
        "the default was reported cleared and a bare add still landed in it: {shown}"
    );

    // Validation happens at the edge, in the core, exactly as `use` does it:
    // an unknown name is exit 4 naming it, and a blank one is exit 2.
    let unknown = run(&["archive", "nope"]);
    assert_eq!(
        unknown.status.code(),
        Some(4),
        "an unknown project must be not_found; stdout was {}",
        String::from_utf8_lossy(&unknown.stdout)
    );
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("nope"),
        "the refusal must name what the caller got wrong: {}",
        String::from_utf8_lossy(&unknown.stderr)
    );
    assert_eq!(
        run(&["archive", ""]).status.code(),
        Some(2),
        "an empty name is bad_request, as it is on `use` (D36)"
    );

    // And the refusal this verb shipped without: archiving `side` a SECOND time
    // changes nothing, so it must not answer like the run that retired it. It
    // used to print the same success line at exit 0 — see the dedicated test
    // below, which is where the reasoning lives.
    let again = run(&["archive", "side"]);
    assert_eq!(
        again.status.code(),
        Some(5),
        "a second archive changes nothing and must not exit 0; stdout was {}",
        String::from_utf8_lossy(&again.stdout)
    );
}

/// D215 at the terminal: `unarchive` is the way back from `archive`, an archived
/// project's tasks stay out of `next` until it is, and naming the project in the
/// filter reaches them anyway.
#[test]
fn unarchive_puts_a_project_back_and_next_skips_it_while_archived() {
    let dir = fresh_config_dir("unarchiveverb");
    let run = |args: &[&str]| {
        bin("unarchiveverb", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    let ok = |args: &[&str]| -> String {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    ok(&["init", "work"]);
    ok(&["init", "old"]);
    ok(&[
        "add",
        "shelved thing",
        "--project",
        "old",
        "--priority",
        "H",
    ]);
    ok(&["add", "live thing", "--project", "work"]);
    ok(&["archive", "old"]);

    let next = ok(&["next"]);
    assert!(next.contains("live thing"), "{next}");
    assert!(!next.contains("shelved thing"), "{next}");
    let named = ok(&["next", "project:old"]);
    assert!(
        named.contains("shelved thing"),
        "naming it reaches it: {named}"
    );

    let line = ok(&["unarchive", "old"]);
    assert!(
        line.contains("old") && line.contains("unarchived"),
        "must name the project and what happened: {line}"
    );
    assert!(
        line.contains("its 1 open task counts again in the working list, as its date allows"),
        "and what that puts back in the working list: {line}"
    );
    let next = ok(&["next"]);
    assert!(next.contains("shelved thing"), "back in rotation: {next}");

    let again = run(&["unarchive", "old"]);
    assert_eq!(again.status.code(), Some(5), "not archived is a conflict");
    let unknown = run(&["unarchive", "nope"]);
    assert_eq!(unknown.status.code(), Some(4), "unknown is not_found");
}

/// Task #274: with a task that is scheduled for later `next` has nothing, so
/// the line may not say that the task is in it.
#[test]
fn unarchive_does_not_say_a_task_for_later_is_in_next() {
    let dir = fresh_config_dir("unarchivelater");
    let ok = |args: &[&str]| -> String {
        let out = bin("unarchivelater", &dir).args(args).output();
        let out = out.expect("run tasqx");
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    ok(&["init", "work"]);
    ok(&["init", "old"]);
    ok(&[
        "add",
        "paint",
        "--project",
        "old",
        "--scheduled",
        "2999-01-01",
    ]);
    ok(&["archive", "old"]);
    let line = ok(&["unarchive", "old"]);
    assert!(ok(&["next"]).contains("Nothing actionable"));
    assert!(!line.contains("next"), "{line}");
    assert!(line.contains("as its date allows"), "{line}");
}

/// The #53 review's first finding, at the terminal: `tasqx archive old` twice
/// printed the same success line and exited 0 both times.
///
/// Kept apart from the verb's own test because it is a different claim. That one
/// asks "does the verb do the job and say what it did"; this one asks "can a
/// human or a script tell the run that retired a project from the run that found
/// it already retired" — D34's rule, and the one this repo's siblings already
/// keep (`use <archived>` is exit 5, `untag <tag the task lacks>` is exit 4).
///
/// The assertions are on the *pair*, not on either run alone. A fix that made
/// the second run print something else while still exiting 0 would leave every
/// script that branches on the exit code exactly as wrong as before, and the
/// no-op run is the one a script is most likely to take for success.
#[test]
fn archiving_an_already_archived_project_is_told_apart_from_archiving_it() {
    let dir = fresh_config_dir("archivetwice");
    let run = |args: &[&str]| {
        bin("archivetwice", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "work"]).status.success());
    assert!(run(&["init", "old"]).status.success());

    let first = run(&["archive", "old"]);
    assert!(
        first.status.success(),
        "the archive that does the work must succeed: {}",
        String::from_utf8_lossy(&first.stderr)
    );

    let second = run(&["archive", "old"]);
    assert_eq!(
        second.status.code(),
        Some(5),
        "a second archive changes nothing, so it must be a conflict; stdout was {}",
        String::from_utf8_lossy(&second.stdout)
    );
    let msg = String::from_utf8_lossy(&second.stderr);
    assert!(
        msg.contains("already archived") && msg.contains("old"),
        "the refusal must name the project and why it was refused: {msg}"
    );
    // The two runs must not be confusable on stdout either: the success line is
    // what a user reads, and printing it again is what made the defect invisible.
    assert_ne!(
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&first.stdout),
        "the no-op run printed the same thing the real one did"
    );

    // The `--json` surface has to refuse too, because that is the one a script
    // reads: `{"archived": true, "default_cleared": false}` at exit 0 came back
    // from every repeat. Post-#194, a CLI refusal under `--json` rides the same
    // `{"ok":false,"error":{...}}` envelope `tasqx api` speaks — what is pinned
    // here is that it is that envelope, and never the success payload's shape.
    let json_again = run(&["--json", "archive", "old"]);
    assert_eq!(
        json_again.status.code(),
        Some(5),
        "--json must not soften the refusal into ok"
    );
    let v: serde_json::Value = serde_json::from_slice(&json_again.stdout).unwrap_or_else(|e| {
        panic!(
            "`--json archive` (refused) did not emit the error envelope on stdout ({e}): {}",
            String::from_utf8_lossy(&json_again.stdout)
        )
    });
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "conflict", "{v}");
    assert!(
        v.get("archived").is_none(),
        "a refused archive must not print the success payload's shape: {v}"
    );

    // The audit surface D22 points at for "where did the default go" must not
    // grow a row per no-op: three archive attempts, one archive event.
    let log = {
        use std::io::Write;
        let mut child = bin("archivetwice", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(
                br#"{"tasqx":"1","id":"e","method":"event.list","params":{"entity":"project","limit":100}}"#,
            )
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("event.list answers JSON")
    };
    let archives = log["result"]["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter(|ev| ev["op"] == "archive" && ev["payload"]["name"] == "old")
        .count();
    assert_eq!(
        archives, 1,
        "a project archived once must have one archive event: {log}"
    );
}
