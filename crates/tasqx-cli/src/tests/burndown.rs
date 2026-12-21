//! Which tasks `chart burndown` counts.

use serde_json::{json, Value};
use tasqx_core::{dispatch, Engine};

use crate::command::{Chart, ChartKind, Command};
use crate::tests::add_of;
use crate::theme::Ctx;
use crate::tui::dashboard_screen::{burndown_members, events_since, lifecycle_events_since};
use crate::verbs::run_chart;
use crate::{chart, theme};

/// `chart burndown` draws "remaining open work", so a cancelled task must
/// leave the scope entirely — otherwise abandoning a task shows up as a flat
/// line instead of a burn-down, and the "N left" footer keeps counting work
/// nobody will ever do. `task.list` keeps its literal "no filter = all rows"
/// contract (D24 is a *report* rule), so the exclusion is spelled out at the
/// The burndown's scope is EVERY task, cancelled ones included.
///
/// It used to exclude them, and that was right for the reconstruction it
/// was written against: forwards, a task whose closing event fell outside
/// the window was guessed to be open, so a cancelled task hung open on the
/// chart forever and the only cure was to drop it. Backwards, its cancel
/// date closes it like any other close — and excluding it would now delete
/// the task from the days it was genuinely open, which is a different wrong
/// answer to the same question.
#[test]
fn the_burndown_scope_is_every_task_and_carries_its_status() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "P" })).unwrap();
    for t in ["one", "two", "three"] {
        e.task_add(&json!({ "title": t, "project": "P" })).unwrap();
    }
    e.task_cancel(&json!({ "ref": "2" })).unwrap();
    e.task_done(&json!({ "ref": "3" })).unwrap();
    let id_of = |short: &str| -> String {
        e.task_get(&json!({ "ref": short })).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (live, gone, finished) = (id_of("1"), id_of("2"), id_of("3"));

    let no_filter: Vec<String> = Vec::new();
    let project_filter = vec!["project:P".to_string()];
    for scope in [&no_filter, &project_filter] {
        let (members, _) = burndown_members(&e, scope).expect("burndown scope resolved");
        let by_id = |id: &str| members.iter().find(|m| m.id == id);

        let open = by_id(&live).expect("scope {scope:?} lost the open task");
        assert!(open.open_now, "the open task must be marked open");

        // Present, and marked closed — that is what lets the chart draw it
        // on the days before it was cancelled and not after.
        let cancelled = by_id(&gone).expect("scope lost the cancelled task");
        assert!(
            !cancelled.open_now,
            "a cancelled task must be carried as closed, not excluded"
        );
        let done = by_id(&finished).expect("scope lost the done task");
        assert!(!done.open_now, "a done task must be carried as closed");
    }
}

/// #663/D173: `burndown_members` no longer composes `project:{p}` itself —
/// its old `--project` flag folded into the same filter-DSL positional
/// `list`/`report`/`agenda` take, so quoting a name with a space is the
/// CALLER's job now (`chart burndown 'project:"Home Renovation"'`), same
/// as it already is for every other filter command. This proves that
/// hand-off still scopes correctly once quoted, on the exact metacharacter
/// set that used to break the old internal `format!("project:{p} ...")`
/// composition: a raw interpolation tokenized `Home Renovation` into
/// `project:Home` plus a stray `Renovation` and the swallowed parse
/// failure rendered "0 left - cleared" over a project with open work, at
/// exit 0.
///
/// Both halves are asserted because either alone leaves the bug: the count
/// proves the filter scopes correctly, the unrelated project's task proves
/// it did not just collapse to "match everything".
#[test]
fn burndown_scope_survives_project_names_with_metacharacters() {
    for name in ["Home Renovation", "a (b)", "say \"hi\"", "work and play"] {
        let e = tasqx_core::Engine::open_in_memory().unwrap();
        e.project_create(&json!({ "name": name })).unwrap();
        e.project_create(&json!({ "name": "Other" })).unwrap();
        for title in ["paint", "sand"] {
            e.task_add(&json!({ "title": title, "project": name }))
                .unwrap();
        }
        // A task in a different project: without it, a filter that collapsed
        // to "match everything" would pass this test too.
        e.task_add(&json!({ "title": "unrelated", "project": "Other" }))
            .unwrap();

        // One argv element, exactly what the shell hands `run_chart` once
        // the caller has quoted the value themselves.
        let filter = vec![format!("project:{}", tasqx_core::filter::quote(name))];
        let (members, label) = burndown_members(&e, &filter).expect("scope resolved");
        assert_eq!(
            members.len(),
            2,
            "project {name:?} must scope to its own 2 tasks"
        );
        assert_eq!(
            label,
            tasqx_core::filter::from_argv(&filter),
            "the chart label is the filter as given"
        );
    }
}

/// #663/D173, end-to-end through the dispatcher `ChartKind::Burndown`'s
/// caller actually runs: `run_chart` hands its `filter` straight to
/// `burndown_members`, so a project filter must reach all the way through
/// to what the chart draws — proven against `run_chart` itself, not just
/// the helper underneath it, so a future arm that stops passing `filter`
/// along would go red here even if `burndown_members` stayed correct.
#[test]
fn chart_burndown_with_a_project_filter_excludes_another_projects_tasks() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "ledger" })).unwrap();
    e.project_create(&json!({ "name": "other" })).unwrap();
    e.task_add(&json!({ "title": "ledger task", "project": "ledger" }))
        .unwrap();
    // Two tasks in a DIFFERENT project: without them, a filter that
    // collapsed to "match everything" would pass this test too.
    e.task_add(&json!({ "title": "other task 1", "project": "other" }))
        .unwrap();
    e.task_add(&json!({ "title": "other task 2", "project": "other" }))
        .unwrap();

    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);
    let (result, _) = run_chart(
        &e,
        &ctx,
        Some(ChartKind::Burndown {
            filter: vec!["project:ledger".to_string()],
            project: None,
            days: Some(1),
        }),
    )
    .expect("chart ran");
    let last = result["series"].as_array().unwrap().last().unwrap();
    assert_eq!(
        last["remaining"],
        json!(1),
        "must count only ledger's own open task, not other's 2: {result}"
    );
    assert_eq!(result["scope"], json!("project:ledger"));
}

/// Review finding on #663: dropping `chart burndown --project` outright
/// was a breaking CLI change the ruling never asked for — a script or a
/// doc still spelling it would fail. `--project <name>` stays as
/// shorthand that appends `project:<name>` (quoted through
/// `filter::quote`, same as the flag always did) to the SAME filter
/// positional #663/D173 added, so it must SCOPE identically to typing
/// the term directly (same members, same `series`) — proven end to end
/// through clap's own parsing and `run_chart`, not just the composition
/// helper underneath it. The `scope` label legitimately differs in
/// spelling (quoted vs. not); that is asserted too, so a future change
/// that quietly stops quoting the flag's value is still visible here.
#[test]
fn chart_burndown_project_flag_scopes_the_same_as_the_filter_term() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "ledger" })).unwrap();
    e.project_create(&json!({ "name": "other" })).unwrap();
    e.task_add(&json!({ "title": "ledger task", "project": "ledger" }))
        .unwrap();
    e.task_add(&json!({ "title": "other task", "project": "other" }))
        .unwrap();

    let ctx = Ctx::new(theme::default_theme(), theme::Caps::PLAIN);
    let run = |argv: &[&str]| -> Value {
        match add_of(argv) {
            Command::Chart(Chart { kind }) => run_chart(&e, &ctx, kind).expect("chart ran").0,
            _ => panic!("expected Command::Chart from argv: {argv:?}"),
        }
    };

    let via_flag = run(&[
        "tasqx",
        "chart",
        "burndown",
        "--project",
        "ledger",
        "--days",
        "1",
    ]);
    let via_term = run(&[
        "tasqx",
        "chart",
        "burndown",
        "project:ledger",
        "--days",
        "1",
    ]);
    assert_eq!(
        via_flag["series"], via_term["series"],
        "--project must scope identically to `project:<name>`: {via_flag} vs {via_term}"
    );
    // `scope` is the filter TEXT, not the scoping itself, and legitimately
    // differs: `filter::quote` quotes unconditionally, so the flag's own
    // composed term reads `project:"ledger"` where the bare positional
    // reads `project:ledger` — same predicate, same tasks, different spelling.
    assert_eq!(via_flag["scope"], json!("project:\"ledger\""));
    assert_eq!(via_term["scope"], json!("project:ledger"));
}

/// The swallow itself, independent of any one bad name: when the composed
/// filter does not parse, the caller must be able to SEE that. While
/// `burndown_members` returned a bare tuple there was no way to tell "this
/// project has no open work" from "the query failed", and the chart rendered
/// the same cleared line for both.
///
/// Driven through a project name that the engine accepts but that no filter
/// grammar could ever be composed for by naive interpolation, so this stays
/// a guard on error PROPAGATION rather than on today's quoting rules.
#[test]
fn a_burndown_filter_failure_is_reported_rather_than_drawn_as_empty() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    // A LIVE project with no tasks in it: `task.list` still parses and
    // validates the filter fine, so this asserts the honest empty case
    // stays empty and Ok — D109 only sharpened the UNKNOWN-name case
    // below, not this one.
    e.project_create(&json!({ "name": "empty-project" }))
        .unwrap();
    let (members, _) =
        burndown_members(&e, &["project:empty-project".to_string()]).expect("parses");
    assert!(
        members.is_empty(),
        "a live project with no open work is legitimately empty, not an error"
    );

    // An unknown project name is now its OWN propagated error (D109):
    // `project:nope` in a filter is `not_found`, naming it, the same
    // guarantee `task.add --project`/`task.modify --project` already give
    // (D23) — no longer a silent empty burndown for what is, in fact, a
    // typo.
    let unknown = burndown_members(&e, &["project:nope".to_string()])
        .expect_err("an unknown project name must propagate as an error, not an empty chart");
    assert_eq!(unknown.code, tasqx_core::ErrorCode::NotFound);
    assert!(unknown.message.contains("nope"), "{}", unknown.message);

    // ...and a filter that cannot parse AT ALL must still come back as
    // Err. `"` alone is unterminable: quoting it is fine, but this
    // bypasses `quote` to simulate any future composition bug reaching
    // `task.list`.
    let bad = dispatch(
        &e,
        "task.list",
        &json!({ "filter": "project:\"oops", "fields": ["id"] }),
    );
    assert!(
        bad.is_err(),
        "an unparseable filter must be an error at the API boundary"
    );
}

/// The burndown scope has no status filter at all, so no status can be
/// forgotten by it.
///
/// It used to be `NOT_CANCELLED`, a filter spelling out every status that
/// counts — and dropping `status:backlog` from it once left the whole suite
/// green while every backlog task silently vanished from every chart. D60
/// removed the filter rather than guarding it: cancelled tasks close on
/// their cancel date now, so there is nothing to exclude, and a class of
/// silent omission goes with it. This asserts the absence, because a filter
/// creeping back in is exactly how it would return.
#[test]
fn the_burndown_scope_filters_on_no_status_at_all() {
    let e = Engine::open_in_memory().unwrap();
    e.project_create(&json!({ "name": "P" })).unwrap();
    for t in ["a", "b"] {
        e.task_add(&json!({ "title": t, "project": "P" })).unwrap();
    }
    // A backlog task: the status the old hand-written filter lost.
    e.task_add(&json!({ "title": "later", "project": "P", "wait": "2099-01-01" }))
        .unwrap();
    e.task_cancel(&json!({ "ref": "2" })).unwrap();

    let (members, _) = burndown_members(&e, &[]).expect("scope resolved");
    assert_eq!(
        members.len(),
        3,
        "every task is in scope, whatever its status — got {members:?}"
    );
    // And each carries its own openness, which is what replaces the filter.
    assert_eq!(
        members.iter().filter(|m| m.open_now).count(),
        2,
        "the cancelled one is carried as closed, not dropped"
    );
}

/// #1111: the chart scope is EVERY task, not `task.list`'s default page.
///
/// `burndown_members` named no `limit`, so D110's default of 100 rows cut
/// the membership, and every done event of a task past the page fell out of
/// scope: a 1100-task store charted W40 as 0 done with 100 completions in
/// it. More tasks than the page, all closed today, must all be counted.
#[test]
fn the_chart_scope_is_every_task_not_one_page() {
    let e = Engine::open_in_memory().unwrap();
    let open = 10;
    let n = tasqx_core::engine::task::DEFAULT_TASK_LIST_LIMIT as usize + 50;
    for i in 0..n {
        e.task_add(&json!({ "title": format!("t{i}") })).unwrap();
    }
    for i in 1..=n - open {
        e.task_done(&json!({ "ref": i.to_string() })).unwrap();
    }

    let anchor = chart::today();
    let (members, _) = burndown_members(&e, &[]).expect("scope resolved");
    assert_eq!(members.len(), n, "every task is a member, not one page");

    let events = events_since(&e, anchor, 5 * 7 + 7).unwrap();
    let done: u32 = chart::throughput(&events, &members, 4, anchor)
        .iter()
        .map(|b| b.done)
        .sum();
    assert_eq!(
        done as usize,
        n - open,
        "throughput counts every completion"
    );

    let events = events_since(&e, anchor, 31).unwrap();
    let series = chart::burndown(&events, &members, 30, anchor);
    assert_eq!(
        series.last().map(|p| p.remaining as usize),
        Some(open),
        "burndown ends on the open count"
    );
}

/// #170: the burndown reads the moves that open and close tasks and nothing
/// else, so a flood of tags cannot push a task's own close off the page.
#[test]
fn the_burndown_reads_only_the_moves_that_open_and_close_tasks() {
    let e = Engine::open_in_memory().unwrap();
    e.task_add(&json!({ "title": "a" })).unwrap();
    e.tag_add(&json!({ "ref": "1", "tags": ["x"] })).unwrap();
    e.task_done(&json!({ "ref": "1" })).unwrap();
    e.task_reopen(&json!({ "ref": "1" })).unwrap();

    let events = lifecycle_events_since(&e, chart::today(), 2).unwrap();
    let ops: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|ev| ev["op"].as_str())
        .collect();
    assert_eq!(ops, ["reopen", "done"], "newest first, no add and no tag");
}
