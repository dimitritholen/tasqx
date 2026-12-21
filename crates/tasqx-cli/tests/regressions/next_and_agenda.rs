//! What `next` picks and what `agenda` places.

use super::support::{bin, fresh_config_dir};

/// `tasqx agenda`, driven as a session, because the two things most likely to be
/// wrong about it are only visible from outside the process.
///
/// The first is the default filter, and it was wrong in the first draft of this
/// verb. A `scheduled` date in the future parks a task in **backlog** until that
/// instant arrives (`types::effective_status`), and `list`'s `@working` is
/// pending|active — so an agenda that inherited `list`'s default showed no
/// Tuesday at all for a task scheduled on Tuesday. That is invisible to a unit
/// test of the renderer, which is handed rows the filter already chose: the
/// filter is composed in `run_agenda` and evaluated in the engine, and only a
/// real store holds a task whose status the store itself derived.
///
/// The second is that the horizon and the omission notes are what the user reads
/// instead of the rows they do not get.
#[test]
fn agenda_shows_what_is_scheduled_and_counts_what_it_could_not_place() {
    let dir = fresh_config_dir("agenda");
    let run = |args: &[&str]| bin("agenda", &dir).args(args).output().expect("run tasqx");

    assert!(run(&["init", "agendaproj"]).status.success());
    // Every date is a signed offset from now rather than a literal, so the
    // fixture means the same thing on every day the suite is ever run — and
    // stays inside `--days`' parse-time ceiling, which a year literal would not.
    for args in [
        &[
            "add",
            "Deadline only",
            "due:+40d",
            "--project",
            "agendaproj",
        ][..],
        // The task the `@working` default silently swallowed: scheduled, in the
        // future, therefore `backlog`, and with no deadline of its own.
        &[
            "add",
            "Scheduled only",
            "scheduled:+39d",
            "--project",
            "agendaproj",
        ][..],
        &["add", "No dates at all", "--project", "agendaproj"][..],
        &["add", "Far future", "due:+400d", "--project", "agendaproj"][..],
        // Already late, so the Overdue group is exercised — and it is the row
        // that must survive every narrowing of the window below.
        &["add", "Late already", "due:-5d", "--project", "agendaproj"][..],
    ] {
        let out = run(args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Wide enough to hold the two tasks 40 days out, and not the one 400 days
    // out. The default fortnight reaches none of the three, which is the other
    // half of the horizon this test drives.
    let days = "60";
    let out = run(&["agenda", "--days", days]);
    assert!(
        out.status.success(),
        "agenda exited {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();

    assert!(
        text.contains("Scheduled only"),
        "a task scheduled in the future is backlog, and an agenda that cannot show it \
         is not an agenda:\n{text}"
    );
    assert!(text.contains("Deadline only"), "{text}");
    // …in that order: the 4th precedes the 5th, whichever field put them there.
    let sched = text.find("Scheduled only").expect("scheduled row");
    let due = text.find("Deadline only").expect("due row");
    assert!(
        sched < due,
        "the agenda orders by time, not by which field carried it:\n{text}"
    );
    assert!(
        text.contains("sched") && text.contains("due"),
        "the WHEN column must name the field that placed each row:\n{text}"
    );

    // Nothing is dropped in silence: both omissions are counted, and each names
    // the way to see what it is holding.
    assert!(
        text.contains("1 undated") && text.contains("tasqx list"),
        "the undated task must be counted, not dropped:\n{text}"
    );
    assert!(
        !text.contains("No dates at all"),
        "an undated task has no day to sit on:\n{text}"
    );
    assert!(
        text.contains("1 further out") && text.contains("--days"),
        "the horizon must report what it cut, with the window that reaches it:\n{text}"
    );
    assert!(
        !text.contains("Far future"),
        "the horizon must actually cut:\n{text}"
    );

    // The horizon is honoured, and `--days` is the whole of the override.
    let narrow = run(&["agenda"]);
    let narrow = String::from_utf8_lossy(&narrow.stdout).to_string();
    assert!(
        !narrow.contains("Deadline only"),
        "the default fortnight cannot reach 40 days out:\n{narrow}"
    );
    assert!(
        narrow.contains("3 further out"),
        "...and must say so rather than showing a nearly empty agenda:\n{narrow}"
    );
    // The one thing a horizon may never hide. `--days` is a question about the
    // future; being late is not in the future.
    assert!(
        narrow.contains("Overdue") && narrow.contains("Late already"),
        "an overdue task must survive every window:\n{narrow}"
    );

    // `--json` describes the same rows the table drew, which is why it is not
    // the raw `task.list` answer: five tasks match the filter, three are drawn.
    let js = run(&["--json", "agenda", "--days", days]);
    let v: serde_json::Value = serde_json::from_slice(&js.stdout).expect("agenda --json is JSON");
    assert_eq!(v["count"], serde_json::json!(3), "{v}");
    assert_eq!(v["agenda"]["undated"], serde_json::json!(1), "{v}");
    assert_eq!(v["agenda"]["beyond_horizon"], serde_json::json!(1), "{v}");

    // D24's rule 2: a caller who names a status is taken literally rather than
    // ANDed into an empty set. `status:done` finds nothing here, but it must
    // find it by ASKING — an exit 2 would mean the composed filter was invalid.
    let done = run(&["agenda", "status:done"]);
    assert!(
        done.status.success(),
        "a filter naming a status must be taken literally: {}",
        String::from_utf8_lossy(&done.stderr)
    );

    // The filter tail is filter DSL, dashes included: `agenda` is in
    // `argv::FILTER_COMMANDS`, so `-tag` reaches the grammar instead of clap.
    let excluded = run(&["agenda", "-nosuchtag", "--days", days]);
    assert!(
        excluded.status.success(),
        "`-tag` must reach the filter grammar: {}",
        String::from_utf8_lossy(&excluded.stderr)
    );
    assert!(
        String::from_utf8_lossy(&excluded.stdout).contains("Scheduled only"),
        "excluding a tag nothing carries must exclude nothing: {}",
        String::from_utf8_lossy(&excluded.stdout)
    );
}

/// #151 (audit-2026-09): `next` took no filter or project scope, unlike
/// `list`/`agenda`/`pick`/`report`.
///
/// `tasqx next --help` showed `Usage: tasqx next [OPTIONS]` with no `[FILTER]`
/// positional at all, and `tasqx next project:fin-9695` was a clap parse
/// error — `unexpected argument 'project:fin-9695' found` — while every
/// sibling read verb took the same token. A developer sitting in one project
/// asking "what now" had no way to scope the answer to it: across a store
/// with several projects `next` picks the single globally highest-urgency
/// unblocked task, which is almost always about something else, and the only
/// workaround (`tasqx list project:X | head -3`) loses the blocked-skipping
/// that is `next`'s entire value — `list` does not mark or exclude blocked
/// rows the way `@working` does.
///
/// Two things are pinned together because a filter that merely REPLACED
/// `@working` (the way `list`/`pick` treat their own default) would make this
/// worse, not better: `tasqx next project:fin` must still skip a blocked task
/// in that project, not resurrect it now that a project filter is in play.
#[test]
fn next_takes_a_filter_and_still_skips_blocked_work_in_scope() {
    let dir = fresh_config_dir("next-filter-scope");
    let run = |args: &[&str]| {
        bin("next-filter-scope", &dir)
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

    ok(&["init", "fin"]);
    ok(&["init", "qore"]);
    // #1 is fin's only unblocked candidate once #2 is blocked on it.
    ok(&["add", "fin blocker", "project:fin"]);
    ok(&["add", "fin blocked", "project:fin"]);
    ok(&["dep", "2", "1"]);
    // #3 outranks everything in fin on urgency, so a plain `next` answers from
    // the wrong project — the exact complaint #151 raised.
    ok(&["add", "qore high task", "project:qore"]);
    ok(&["modify", "3", "--priority", "high"]);

    let cross_project = ok(&["next"]);
    assert!(
        cross_project.contains("qore high task"),
        "sanity: an unscoped `next` answers globally, from qore: {cross_project}"
    );

    // The exact repro: a project-scoped filter must reach `next` as clap
    // grammar, not error out of it.
    let scoped = ok(&["next", "project:fin"]);
    assert!(
        scoped.contains("fin blocker"),
        "`next project:fin` must answer from fin's own working set: {scoped}"
    );
    assert!(
        !scoped.contains("qore"),
        "the project filter must actually narrow the candidates, not just parse: {scoped}"
    );
    assert!(
        !scoped.contains("fin blocked"),
        "the filter must be ANDed with @working, not substituted for it — a \
         blocked task in the scoped project must still be skipped: {scoped}"
    );

    // `-tag` stays typable on `next` too, the same pre-pass every other filter
    // command gets (`argv::FILTER_COMMANDS`).
    ok(&["tag", "1", "urgent"]);
    let excluded = ok(&["next", "-urgent"]);
    assert!(
        !excluded.contains("fin blocker"),
        "`-urgent` must exclude the tagged task, not fail to parse: {excluded}"
    );

    // D213: one implementation. `next --json` and `task.next` over the API
    // name the same task, unscoped and scoped.
    use std::io::Write;
    let api_pick = |params: &str| -> i64 {
        let mut child = bin("next-filter-scope", &dir)
            .arg("api")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn tasqx api");
        let envelope =
            format!(r#"{{"tasqx":"1","id":"n","method":"task.next","params":{params}}}"#);
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(envelope.as_bytes())
            .expect("write envelope");
        let out = child.wait_with_output().expect("wait");
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one response");
        v["result"]["task"]["short_id"].as_i64().expect("a task")
    };
    let cli_pick = |args: &[&str]| -> i64 {
        let v: serde_json::Value = serde_json::from_str(&ok(args)).expect("--json output");
        v["tasks"][0]["short_id"].as_i64().expect("a task")
    };
    assert_eq!(cli_pick(&["next", "--json"]), api_pick("{}"));
    assert_eq!(
        cli_pick(&["next", "--json", "project:fin"]),
        api_pick(r#"{"filter":"project:fin"}"#)
    );
}

/// #90 gave `next` `--card`/`--ascii` beside the `filter` tail #151 gave it
/// above, both bound to the same `Command::Next` variant — so a regression in
/// `Command::filter_tail_mut`'s `Command::Next(Next { filter, .. })` pattern
/// (the `..` that skips the new fields) would either fail to compile or make one
/// half of the parse invisible to the other. This drives the real binary to
/// pin that `--card` and a project filter parse together, and that the filter
/// still narrows the candidate the same way it does without `--card`.
#[test]
fn next_card_and_a_filter_coexist() {
    let dir = fresh_config_dir("next-card-filter");
    let run = |args: &[&str]| {
        bin("next-card-filter", &dir)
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

    ok(&["init", "demo"]);
    ok(&["init", "other"]);
    ok(&["add", "demo task", "project:demo"]);
    ok(&["add", "other high task", "project:other"]);
    ok(&["modify", "2", "--priority", "high"]);

    let scoped = ok(&["next", "--card", "project:demo"]);
    assert!(
        scoped.starts_with('┌'),
        "`--card` must still draw the D146 box card once a filter word follows it: {scoped}"
    );
    assert!(
        scoped.contains("demo task"),
        "`project:demo` must narrow `next --card` to that project: {scoped}"
    );
    assert!(
        !scoped.contains("other high task"),
        "the filter must actually exclude the other project's higher-urgency task, not just parse: {scoped}"
    );
}

/// D238: a proposal has no agreed date, so the agenda leaves it out by default
/// — not even as overdue — and shows it only when the filter names triage.
#[test]
fn agenda_leaves_proposals_out_unless_asked() {
    let dir = fresh_config_dir("agenda-triage");
    let run = |args: &[&str]| {
        bin("agenda-triage", &dir)
            .args(args)
            .output()
            .expect("run tasqx")
    };
    assert!(run(&["init", "triageproj"]).status.success());
    for args in [
        &["add", "Late proposal", "due:-5d", "--triage"][..],
        &["add", "Late work", "due:-5d"][..],
    ] {
        assert!(run(args).status.success(), "{args:?}");
    }
    let text = String::from_utf8_lossy(&run(&["agenda"]).stdout).to_string();
    assert!(text.contains("Late work"), "{text}");
    assert!(!text.contains("Late proposal"), "{text}");
    let asked = String::from_utf8_lossy(&run(&["agenda", "status:triage"]).stdout).to_string();
    assert!(asked.contains("Late proposal"), "{asked}");
}
