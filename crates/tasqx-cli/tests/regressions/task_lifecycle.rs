//! What `done`, `cancel`, `stop` and `undo` change, and what they say about it.

use super::support::{bin, fresh_config_dir};

/// P1a — `cancel` and `done` must AGREE about the dependents they released.
///
/// D11 makes cancelling a blocker release its dependents precisely so the graph
/// stays honest, and the human surface said nothing: `cancel` printed
/// `#1 -> cancelled` while `--json cancel 1` on the same fixture returned
/// `"unblocked":[2]`. The tool computed the cascade, stored it, answered the API
/// with it, and dropped it on the only surface a person reads — the invisible
/// field, again.
///
/// `done` and `cancel` are asserted TOGETHER because they return the same
/// cascade from the same helper (`compute_unblocked`). One of them rendering it
/// is not the property worth guarding; both of them rendering it the same way
/// is, since a reader who learns "unblocked" from `done` will read its absence
/// under `cancel` as "nothing was released". (It was `now actionable:` before
/// D126 gave the released task a line of its own under the card.)
#[test]
fn both_done_and_cancel_name_the_dependents_they_released() {
    for verb in ["done", "cancel"] {
        let tag = format!("unblocked-{verb}");
        let dir = fresh_config_dir(&tag);
        let run = |args: &[&str]| bin(&tag, &dir).args(args).output().expect("run tasqx");

        assert!(run(&["init", "P"]).status.success(), "init");
        assert!(run(&["add", "Blocker"]).status.success(), "add blocker");
        assert!(run(&["add", "Dependent"]).status.success(), "add dependent");
        assert!(run(&["dep", "2", "1"]).status.success(), "dep");

        let out = run(&[verb, "1"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{verb} 1` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("#2"),
            "`{verb}` released #2 — the API says so — and must name it: {stdout}"
        );
        assert!(
            stdout.contains("#2  unblocked"),
            "`{verb}` must label the release the same way its twin does: {stdout}"
        );
    }
}

/// P1a, the other half: a verb that released NOTHING must not claim it did.
///
/// A guard that only checks the list appears passes just as well against a
/// renderer that prints "unblocked" unconditionally, which would be a worse
/// bug than the silence it replaced.
#[test]
fn neither_verb_announces_a_release_that_did_not_happen() {
    for verb in ["done", "cancel"] {
        let tag = format!("norelease-{verb}");
        let dir = fresh_config_dir(&tag);
        let run = |args: &[&str]| bin(&tag, &dir).args(args).output().expect("run tasqx");

        assert!(run(&["init", "P"]).status.success(), "init");
        assert!(run(&["add", "Lonely"]).status.success(), "add");

        let out = run(&[verb, "1"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{verb} 1` failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !stdout.contains("unblocked"),
            "`{verb}` released nothing and must say nothing: {stdout}"
        );
    }
}

/// P1b — the completion timestamp is stored, returned by the API, and was
/// rendered by exactly one surface.
///
/// `done` printed `completed <ts>`; `show` did not, though `--json show` carried
/// `"completed"`. So the moment a task was finished was readable for exactly as
/// long as the `done` line stayed on screen, and the detail view — the surface
/// whose entire job is showing a task's fields — omitted it.
///
/// Both surfaces are asserted, for the reason the filter corpus in `filters.rs`
/// exists: the property is that they agree, not that one of them works.
#[test]
fn the_completion_timestamp_reaches_every_human_surface() {
    let dir = fresh_config_dir("completed-shown");
    let run = |args: &[&str]| {
        bin("completed-shown", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "P"]).status.success(), "init");
    assert!(run(&["add", "Alpha"]).status.success(), "add");

    // The UTC date on both sides of the write, so a run that crosses midnight
    // is recognised rather than failed (see the wording assertion below).
    let before_day = tasqx_core::clock::now().to_string()[..10].to_string();
    let done = run(&["done", "1"]);
    let after_day = tasqx_core::clock::now().to_string()[..10].to_string();
    assert!(
        done.status.success(),
        "done: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    let done_out = String::from_utf8_lossy(&done.stdout);

    // The timestamp the API carries, so the assertions below compare the
    // surfaces against one value rather than against each other's formatting.
    let json = run(&["--json", "show", "1"]);
    let raw = String::from_utf8_lossy(&json.stdout);
    let v: serde_json::Value = serde_json::from_str(&raw).expect("--json show parses");
    let ts = v
        .get("completed")
        .and_then(|c| c.as_str())
        .expect("the API carries `completed`")
        .to_string();

    // D126 spells the moment on `done` as a calendar day and no clock:
    // `done today`, from that same stored instant, through `day_ago` — the
    // past-facing half of the vocabulary. It was a 30-cell instant in
    // nanoseconds. `yesterday` only when the completion's UTC day is no
    // longer today's, which is a completion stamped just before midnight.
    //
    // Which of the two is right depends on the UTC date, so the date is read
    // on both sides of the write: when the run did not cross midnight the
    // wording is pinned exactly, and when it did (once a day, for one run)
    // both readings are true and either is accepted. The old test read the
    // date once, after the write, and failed outright on that crossing.
    let want = if before_day == after_day {
        vec![format!(
            "done {}",
            if ts[..10] == after_day {
                "today"
            } else {
                "yesterday"
            }
        )]
    } else {
        vec!["done today".to_string(), "done yesterday".to_string()]
    };
    assert!(
        want.iter().any(|w| done_out.contains(w)),
        "`done` must name the moment ({ts}), as one of {want:?}: {done_out}"
    );
    assert!(
        !done_out.contains(&ts[11..16]) || ts[11..16] == *"00:00",
        "`done` printed a clock ({}), which is UTC and reads as the wall \
         clock it is not (D126 l): {done_out}",
        &ts[11..16]
    );

    // D122: the terminal spells the moment as a calendar day by default
    // (`today 10:05 (just now)`), so the exact value is asserted where the
    // reader asked for it, under `detail.time_format = iso`.
    let show = run(&["show", "1"]);
    let show_out = String::from_utf8_lossy(&show.stdout);
    let row = show_out
        .lines()
        .find(|l| l.trim_start().starts_with("completed"))
        .unwrap_or_else(|| panic!("`show` has no completed row: {show_out}"));
    assert!(
        row.contains("today"),
        "the moment is not spelled as a day: {row:?}"
    );
    assert!(
        run(&["config", "set", "detail.time_format", "iso"])
            .status
            .success(),
        "config set"
    );
    let show = run(&["show", "1"]);
    let show_out = String::from_utf8_lossy(&show.stdout);
    assert!(
        show_out.contains(&ts),
        "`show` must render the `completed` value the API returns ({ts}): {show_out}"
    );
    assert!(
        run(&["config", "set", "detail.time_format", "both"])
            .status
            .success(),
        "config reset"
    );

    // A task that was never completed has no such moment, and a detail view
    // that prints an empty `completed` line for every pending task is the
    // mirror-image bug.
    assert!(run(&["add", "Beta"]).status.success(), "add beta");
    let pending = String::from_utf8_lossy(&run(&["show", "2"]).stdout).to_string();
    assert!(
        !pending.contains("completed"),
        "a pending task has no completion moment and must not show one: {pending}"
    );
}

/// #55 — `tasqx undo` end to end, through the real binary.
///
/// The binary and not a unit test for the two things that only exist above the
/// engine: the exit code a script branches on (5 for an operation outside the
/// closed set), and the fact that an argument-free verb reaches its handler at
/// all — `undo` has no ref to mistype, so a verb that never routed would look
/// identical to one that had nothing to do.
#[test]
fn undo_reverses_the_last_change_and_refuses_the_operations_it_cannot() {
    let dir = fresh_config_dir("undoverb");
    let run = |args: &[&str]| {
        bin("undoverb", &dir)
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
    ok(&["add", "paint the hall"]);
    ok(&["tag", "1", "api", "release"]);
    ok(&["untag", "1", "api"]);

    // The line has to name the operation AND the task: `undo` takes no
    // argument, so this is the user's only confirmation that it hit the thing
    // they meant.
    let undone = ok(&["undo"]);
    // D126 names the operation by the verb that did it (`untag` for
    // `tag.remove`).
    assert!(
        undone.contains("undid untag") && undone.contains("#1"),
        "the undo line must name the operation and the task: {undone}"
    );
    assert!(
        undone.contains("paint the hall"),
        "and the title — a short_id alone is not recognizable at a glance: {undone}"
    );
    assert!(undone.contains("+api"), "and what came back: {undone}");
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""api""#),
        "the tag must really be back in the store: {shown}"
    );

    // Rule 1: the reversed event stays in the log, with the compensating one
    // behind it. `chart` reads the log, so a rewritten history would show here.
    let log = ok(&["--json", "chart", "throughput"]);
    assert!(!log.is_empty(), "chart must still read the log: {log}");

    // There is no redo: the second undo finds the first one as the newest event.
    let again = run(&["undo"]);
    assert_eq!(
        again.status.code(),
        Some(5),
        "undo of an undo must refuse; stdout was {}",
        String::from_utf8_lossy(&again.stdout)
    );
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("no redo"),
        "the refusal must say why: {}",
        String::from_utf8_lossy(&again.stderr)
    );

    // An operation outside the closed set refuses BY NAME and points at the
    // verb that does take it back — exit 5, and the store untouched.
    ok(&["start", "1"]);
    let refused = run(&["undo"]);
    assert_eq!(
        refused.status.code(),
        Some(5),
        "starting a task is not undoable; stdout was {}",
        String::from_utf8_lossy(&refused.stdout)
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("`start`") && stderr.contains("tasqx stop"),
        "the refusal must name the op and the way back: {stderr}"
    );
    let shown = ok(&["--json", "show", "1"]);
    assert!(
        shown.contains(r#""status": "active""#) || shown.contains(r#""status":"active""#),
        "a refused undo must leave the task exactly as it was: {shown}"
    );

    // The alias DESIGN promised. A verb whose alias never routes is the shape
    // that let `tag`/`untag` sit in the spec unbuilt.
    ok(&["stop", "1"]);
    ok(&["annotate", "1", "wrong task"]);
    let aliased = ok(&["u"]);
    assert!(
        aliased.contains("undid annotate"),
        "`tasqx u` must be `tasqx undo`: {aliased}"
    );
}

/// #185: `stop` printed the interval it had just closed under the label
/// `tracked` — the exact word `show`, `--json` and `report` use for the
/// *cumulative* total. On a task that already carried an hour of tracked
/// time, stopping a fresh few-second interval read `Stopped  ·  tracked
/// PT3S`, and nothing on the line ever named the real total. A reader who
/// bills by tracked time has no way to tell the two meanings apart without a
/// second `show` call.
///
/// Seeded through `import` (D42's `active_since`/`tracked_seconds` pair)
/// rather than a real sleep: elapsed wall-clock through `start`/`stop` is
/// under a second in a test, which would make the interval and the total
/// coincide and prove nothing. Importing an already-active task, 1h41 in, with
/// an `active_since` two hours back gives an interval that reads differently
/// from the total beside it (`2h` against `3h41`). It was 2020 until D126: at
/// that length the two read alike, and a total that reads the same as its
/// interval is not printed twice.
#[test]
fn stop_reports_the_same_tracked_total_show_does() {
    let dir = fresh_config_dir("stop-tracked-word");
    let mut fixture = std::env::temp_dir();
    fixture.push(format!(
        "tasqx-stop-tracked-word-{}.json",
        std::process::id()
    ));
    // The interval the line must name is derived from the total the binary
    // stored, not from this test's clock (WSL2 was seen to step 2.4 s).
    let two_hours_ago =
        (tasqx_core::clock::now() - jiff::SignedDuration::from_hours(2)).to_string();
    std::fs::write(
        &fixture,
        serde_json::json!({ "tasks": [{
            "id": "019f0000-0000-7000-8000-0000000000a1",
            "short_id": 1,
            "title": "already an hour in",
            "status": "active",
            "tracked_seconds": 6060,
            "active_since": two_hours_ago,
        }]})
        .to_string(),
    )
    .expect("write import fixture");

    let run = |args: &[&str]| {
        bin("stop-tracked-word", &dir)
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

    let fixture_str = fixture.to_str().expect("fixture path is UTF-8");
    ok(&["import", fixture_str]);

    let stopped = ok(&["stop", "1"]);

    // The exact total, from `show --json`, in the minutes `stop` prints it
    // in (`3h41`): hours and minutes truncated, never rounded, since a total
    // rounded up to its estimate reads as the estimate used up.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(&["--json", "show", "1"])).expect("show --json");
    let total = shown["tracked"].as_str().expect("show must carry tracked");
    let total_secs = tasqx_core::datetime::duration_secs(total).expect("show's tracked must parse");
    let exact = format!("{}h{:02}", total_secs / 3600, (total_secs % 3600) / 60);

    assert!(
        stopped.contains(&format!("tracked {exact}")),
        "`stop` must call the cumulative total `tracked`, exactly (show says tracked \
         {total} = {exact}): {stopped:?}"
    );
    let interval = total_secs - 6060;
    let interval = if (interval % 3600) / 60 == 0 {
        format!("{}h", interval / 3600)
    } else {
        format!("{}h{:02}", interval / 3600, (interval % 3600) / 60)
    };
    assert!(
        stopped.contains(&format!("stopped after {interval}")),
        "and the interval must not be called `tracked`: {stopped:?}"
    );
}
