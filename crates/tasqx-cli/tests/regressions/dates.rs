//! How a typed date or clock time is read, as a field and as a filter bound.

use super::support::{bin, fresh_config_dir};

/// A task parked behind a future `wait` never came back.
///
/// `tasqx add x wait:2027-01-01` files the task in `backlog`, out of the default
/// view — correct. But moving the wait into the *past* left it in `backlog` and
/// still absent from `list`: the transition DESIGN specifies
/// (`backlog --> pending: wait/schedule reached`) existed nowhere, and `modify`
/// cannot set a status, so nothing the user could type released it. This runs
/// the real binary because "absent from `tasqx list`" is the whole bug.
#[test]
fn a_wait_that_has_passed_brings_the_task_back_into_list() {
    let dir = fresh_config_dir("wait-release");
    let add = bin("wait-release", &dir)
        .args(["add", "waiter", "wait:2999-01-01"])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    assert!(
        String::from_utf8_lossy(&add.stdout).contains("backlog"),
        "a future wait must still park the task in the backlog"
    );

    let listed = bin("wait-release", &dir)
        .arg("list")
        .output()
        .expect("run list");
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains("No tasks match"),
        "while the wait is ahead the task stays out of the default view"
    );

    let modified = bin("wait-release", &dir)
        .args(["modify", "1", "wait:2020-01-01"])
        .output()
        .expect("run modify");
    assert!(
        modified.status.success(),
        "modify failed: {}",
        String::from_utf8_lossy(&modified.stderr)
    );

    let listed = bin("wait-release", &dir)
        .arg("list")
        .output()
        .expect("run list");
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(
        stdout.contains("waiter"),
        "a passed wait must return the task to `list`: {stdout}"
    );

    let shown = bin("wait-release", &dir)
        .args(["show", "1"])
        .output()
        .expect("run show");
    let shown = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown.contains("pending"),
        "`show` must agree with `list`: {shown}"
    );
}

/// J1 — `due.before:`/`due.after:` took ONLY strict RFC3339, so five of the six
/// date spellings tasqx's own error message advertises matched zero rows.
///
/// `tasqx add "x" due:tomorrow` followed by `tasqx list due.before:friday`
/// printed `No tasks.` at exit 0 with the task sitting in the store — the
/// primary query of a task manager returning a wrong answer indistinguishable
/// from a right one. The one spelling that worked
/// (`2030-01-01T00:00:00Z`) is the one a human is least likely to type.
///
/// Only the real binary proves the whole path: the spelling has to survive
/// argv, sugar, the filter tokenizer and the engine before it reaches a date
/// parser, and a hand-built filter string in a unit test can be written to skip
/// three of those four.
#[test]
fn a_due_bound_takes_the_dates_the_tool_advertises_and_refuses_the_rest() {
    let dir = fresh_config_dir("due-bound");
    let add = bin("due-bound", &dir)
        .args(["add", "ship it", "due:tomorrow"])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );
    // A task due tomorrow is NOT inside every advertised bound on every
    // calendar day: on the last day of a month, tomorrow is next month and
    // `due.before:eom` correctly matches nothing (observed 2026-07-31). Seed a
    // second task whose due — the first of the current month, in the UTC
    // calendar the date grammar resolves against — is strictly before `eom`,
    // `"in 2 weeks"`, and every fixed future spelling, whatever day the suite
    // runs, so a bound failing to FIND it can only mean the bound was
    // mis-parsed, never that the calendar disagreed.
    let first_of_month = tasqx_core::clock::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .date()
        .first_of_month()
        .to_string();
    let add = bin("due-bound", &dir)
        .args(["add", "close the books", &format!("due:{first_of_month}")])
        .output()
        .expect("run add");
    assert!(
        add.status.success(),
        "add failed: {}",
        String::from_utf8_lossy(&add.stderr)
    );

    // Every spelling the date-error message recommends, in the widest form so
    // the answer cannot depend on which day the suite runs.
    // A spelling containing a space takes the literal-quote form, which is what
    // the tool teaches everywhere since N1a removed the argv re-quoting guess.
    for bound in [
        r#""in 2 weeks""#,
        "eom",
        "2099-12-31",
        "2099-12-31T17:00",
        "+1y",
    ] {
        let out = bin("due-bound", &dir)
            .args(["list", &format!("due.before:{bound}")])
            .output()
            .expect("run list");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`due.before:{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("close the books"),
            "`due.before:{bound}` must find a task due on the first of this month, got: {stdout}"
        );
    }

    // And the other half: an unreadable bound is refused by name rather than
    // answered with the same empty list a genuine no-match produces.
    let out = bin("due-bound", &dir)
        .args(["list", "due.before:tomorow"])
        .output()
        .expect("run list");
    assert!(
        !out.status.success(),
        "a misspelled date bound must not exit 0"
    );
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        msg.contains("tomorow"),
        "the error must name the offending value: {msg}"
    );
    assert!(
        !msg.contains("No tasks"),
        "a typo must never be answered with an empty result set: {msg}"
    );
}

/// P1b, second half — DESIGN.md advertises `completed.after:-7d` as a working
/// query and the filter refused it as an unknown token.
///
/// Code and spec disagreed, and the spec is the reachable reading: the field
/// exists on every row, the API returns it, and `due.before:`/`due.after:`
/// already fix the shape a date-bounded field takes (D33). So the filter grew
/// the pair rather than the manual losing the example.
///
/// Driven through the REAL BINARY because every bug in this area lived between
/// argv and the parser.
#[test]
fn a_completed_bound_selects_by_when_a_task_was_finished() {
    let dir = fresh_config_dir("completed-bound");
    let run = |args: &[&str]| {
        bin("completed-bound", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };

    assert!(run(&["init", "P"]).status.success(), "init");
    assert!(run(&["add", "Finished"]).status.success(), "add");
    assert!(run(&["add", "Open"]).status.success(), "add");
    assert!(run(&["done", "1"]).status.success(), "done");

    // The spelling DESIGN.md advertises, and its `before` twin. `-7d` is in the
    // past and `+7d` in the future, so a task completed just now falls after
    // the first and before the second regardless of when the suite runs.
    for bound in ["completed.after:-7d", "completed.before:+7d"] {
        let out = run(&["list", bound, "status:done"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains("Finished"),
            "`{bound}` must select the completed task: {stdout}"
        );
        // The task that was never completed has no completion instant, so no
        // bound on that field can select it — the same rule `due.before:` has
        // for a task with no due date.
        assert!(
            !stdout.contains("Open"),
            "`{bound}` must not select an uncompleted task: {stdout}"
        );
    }

    // The other direction of each bound excludes it, which is what proves the
    // comparison runs rather than the predicate matching everything.
    for bound in ["completed.before:-7d", "completed.after:+7d"] {
        let out = run(&["list", bound]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "`{bound}` must be accepted: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !stdout.contains("Finished"),
            "`{bound}` must exclude it: {stdout}"
        );
    }

    // D33: an unreadable bound is refused by name, not answered with the empty
    // list a genuine no-match produces.
    let out = run(&["list", "completed.after:yesterdya"]);
    assert!(
        !out.status.success(),
        "a misspelled completed bound must not exit 0"
    );
    let msg = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        msg.contains("yesterdya"),
        "the error must name the offending value: {msg}"
    );
}

/// P3c: an out-of-range date was refused with `jiff`'s internals — "parameter
/// 'Unix timestamp seconds' is not in the required range of …" — naming neither
/// the value typed nor anything that would have worked.
///
/// Both spellings of the same request are driven: the `due:` sugar the CLI
/// parses itself and the `--due` flag, because they reach `parse_when` from two
/// different places in `verbs/` and a fix wired into one would leave the other
/// leaking. And `scheduled`, because it is a third call site of the same
/// function on the same command.
#[test]
fn an_out_of_range_date_is_refused_in_this_tools_words() {
    let dir = fresh_config_dir("date-range");
    let run = |args: &[&str]| {
        bin("date-range", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    run(&["init", "work"]);

    for args in [
        vec!["add", "probe", "due:9999-12-31"],
        vec!["add", "probe", "--due", "9999-12-31T23:59"],
        vec!["add", "probe", "--scheduled", "9999-12-31"],
    ] {
        let out = run(&args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} should be bad_request: {err}"
        );
        assert!(
            err.contains("9999-12-31"),
            "{args:?}: value not named: {err}"
        );
        assert!(
            err.contains("9999-12-30"),
            "{args:?}: no usable bound named: {err}"
        );
        for leak in ["Unix timestamp", "parameter", "overflowed", "-377705023201"] {
            assert!(
                !err.contains(leak),
                "{args:?}: jiff internals leaked ({leak:?}): {err}"
            );
        }
    }

    // The near side of the boundary still works — a guard that only proved the
    // refusal would be satisfied by a parser that refused every date.
    let ok = run(&["add", "probe", "due:9999-12-30"]);
    assert!(
        ok.status.success(),
        "a storable date was refused: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

/// D132: a clock time typed with no offset is UTC, whatever `$TZ` says.
///
/// Reproduced on a Europe/London box in summer time: `add "C"
/// due:2026-09-13T09:00` stored `2026-09-13T08:00:00Z`, and `list` then showed
/// `today 08:00` — an hour off what was typed, in a view that prints UTC. The
/// child runs under a POSIX `TZ` nine hours east so the drift is unmistakable
/// and no tz database is needed. Every CLI spelling is driven: the inline sugar,
/// each date flag, and `modify`'s flag, because each reaches the parser from its
/// own call site.
#[test]
fn a_typed_clock_time_is_stored_as_that_utc_clock_whatever_tz_says() {
    let dir = fresh_config_dir("utc-clock");
    let run = |args: &[&str]| {
        let out = bin("utc-clock", &dir)
            .env("TZ", "JST-9")
            .args(args)
            .output()
            .expect("run tasqx");
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    let field = |id: &str, name: &str| -> String {
        let out = run(&["--json", "show", id]);
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        v[name].as_str().unwrap_or_default().to_string()
    };
    run(&["init", "work"]);

    run(&[
        "add",
        "C",
        "due:2026-09-13T09:00",
        "remind:2026-09-13T08:00",
    ]);
    assert_eq!(field("1", "due"), "2026-09-13T09:00:00Z");
    assert_eq!(field("1", "remind"), "2026-09-13T08:00:00Z");

    run(&[
        "add",
        "D",
        "--due",
        "2026-09-20 17:30",
        "--scheduled",
        "2026-09-19T08:00",
        "--wait",
        "2026-09-18T07:45",
    ]);
    assert_eq!(field("2", "due"), "2026-09-20T17:30:00Z");
    assert_eq!(field("2", "scheduled"), "2026-09-19T08:00:00Z");
    assert_eq!(field("2", "wait"), "2026-09-18T07:45:00Z");

    run(&["modify", "2", "--due", "2026-09-21T06:00"]);
    assert_eq!(field("2", "due"), "2026-09-21T06:00:00Z");

    // An offset written out keeps its meaning.
    run(&["modify", "2", "--due", "2026-09-21T06:00:00+02:00"]);
    assert_eq!(field("2", "due"), "2026-09-21T04:00:00Z");
}
