//! What `pick` offers, refuses and reports.

use clap::Parser;
use serde_json::json;

use crate::backend::Backend;
use crate::command::Cli;
use crate::theme::{Caps, Ctx};
use crate::tui::pick_screen::{
    candidates_in_pages, merge_pages, no_candidates, nothing_picked, pick_candidates, pick_result,
    pick_rows, picked_summary, PICK_NEEDS_A_TERMINAL,
};
use crate::{render, theme, tui};

// ---- `tasqx pick` (D55) --------------------------------------------------

/// A plain context: no ANSI, so the assertions below are about the words in
/// the line rather than about the escape sequences around them.
fn plain_ctx() -> Ctx {
    Ctx::new(theme::load("nord", None), Caps::PLAIN)
}

/// The mapping from a `task.list` answer to screen rows. Every row on this
/// screen decides which task `s` starts, and the whole path around it
/// needs a real terminal — so a mapping that read `id` where it meant
/// `short_id` would leave the suite green with the browser unusable. What
/// the row DRAWS is `list`'s renderer's business now (D124), tested in
/// `tui::pick`; what this pins is identity.
#[test]
fn pick_rows_carry_the_identity_the_screen_starts_by() {
    let listed = json!({ "tasks": [
        { "short_id": 42, "id": "uuid-not-this-one", "title": "Ship the freeze",
          "project": "work.tasqx", "priority": "H", "urgency": 11.84,
          "tags": ["release", "api"] },
        { "short_id": 7, "title": "No priority here" },
    ]});
    let rows = pick_rows(&listed);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].short_id, 42, "the ref must be the short_id");
    assert_eq!(rows[0].title, "Ship the freeze");
    // A task missing the optional fields is still a pickable row.
    assert_eq!(rows[1].short_id, 7);
}

/// D124: the browser reads the whole candidate set, not `task.list`'s
/// first page (D110's default of 100): a search cannot find what was
/// never read, and `100 tasks` over a larger set is rule 10 broken.
#[test]
fn pick_reads_every_page_of_its_candidates() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    // Past two pages of 200 and past D110's 100, so neither one call at
    // the page size nor one at D110's default can pass for the loop.
    for i in 0..450 {
        e.task_add(&json!({ "title": format!("task {i}") }))
            .unwrap();
    }
    let mut be = Backend::Local(e);
    let listed = candidates_in_pages(&mut be, "@working", 200, None).unwrap();
    assert_eq!(pick_rows(&listed).len(), 450);
    assert_eq!(
        listed["count"],
        json!(450),
        "the count is the set, not a page"
    );
}

/// Review 7 #2 (D236): `pick` chooses, so another holder's claim is not
/// offered whatever the filter — `+api` included — while the shell's own is.
#[test]
fn pick_never_offers_another_holders_claim() {
    let e = tasqx_core::Engine::open_in_memory().unwrap();
    for title in ["mine", "theirs", "free"] {
        e.task_add(&json!({ "title": title, "tags": ["api"] }))
            .unwrap();
    }
    e.task_claim(&json!({ "ref": 1 })).unwrap();
    e.task_claim(&json!({ "ref": 2, "actor": "agent-9" }))
        .unwrap();
    let mut be = Backend::Local(e);
    let listed = pick_candidates(&mut be, "+api", Some("user")).unwrap();
    let ids: Vec<i64> = pick_rows(&listed).iter().map(|r| r.short_id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(!ids.contains(&2), "{ids:?}");
}

/// An empty `task.list` answer must produce no rows, which is what makes
/// `run_pick` refuse instead of opening an alt screen whose only available
/// action is leaving it.
#[test]
fn an_empty_task_list_yields_no_pick_rows() {
    assert!(pick_rows(&json!({ "tasks": [] })).is_empty());
    assert!(
        pick_rows(&json!({})).is_empty(),
        "a missing key is not rows"
    );
}

/// Nothing to pick is exit 4, and the message has to quote the filter back.
/// "No tasks." would be ambiguous in the one place it matters: an empty
/// working set and a filter that excludes everything look identical from
/// outside, and only the text can tell the user which one they hit.
#[test]
fn nothing_to_pick_is_a_not_found_that_names_the_filter() {
    let e = no_candidates("project:work +api");
    assert_eq!(e.exit_code(), 4, "an empty candidate set may not exit 0");
    assert!(e.message.contains("project:work +api"), "{}", e.message);
    assert!(
        e.message.contains("tasqx list"),
        "the refusal must name a way to look: {}",
        e.message
    );
}

/// D128: leaving the browser without starting a task is exit 0. D55 made
/// it exit 4 because `pick` was a CHOOSER whose entire output was the
/// start; D124 turned it into the task browser, where `j`/`k` move, `/`
/// searches and Enter reads a card, so closing it having read is the
/// ordinary way to use it. A shell that treats `q` as a failure breaks
/// `pick && …`, a prompt indicator, and any script that opens it to look.
#[test]
fn leaving_the_browser_without_starting_a_task_is_exit_0() {
    let (body, render) = nothing_picked().expect("closing the browser is not a failed run");
    assert_eq!(
        body["started"],
        json!(false),
        "`--json` has to say a task was not started: {body}"
    );
    assert!(
        render.is_empty(),
        "a browser you closed leaves no line in the scrollback: {render:?}"
    );
}

/// D128 moves the LEAVE, not the refusals. A request that could not be
/// served stays non-zero: an empty candidate set is still `not_found`
/// (exit 4, the test above this one), and a piped `pick` is still exit 2
/// (`help.rs::pick_refuses_a_piped_stdout_with_a_nonzero_exit`).
#[test]
fn a_request_that_could_not_be_served_is_still_non_zero() {
    assert_eq!(
        no_candidates("@working").exit_code(),
        4,
        "an empty store is a request pick could not serve, not a session the user ended"
    );
    assert!(
        nothing_picked().is_ok(),
        "…and the leave it is contrasted with is not"
    );
}

/// The refusal a script hits. It must name the commands that answer the
/// same question without a screen — "needs a terminal" alone leaves the
/// reader with nothing to type next — and those commands must be real,
/// which is what the parse below checks.
#[test]
fn the_non_interactive_refusal_names_commands_that_exist() {
    assert!(
        PICK_NEEDS_A_TERMINAL.contains("interactive terminal"),
        "{PICK_NEEDS_A_TERMINAL}"
    );
    assert!(
        PICK_NEEDS_A_TERMINAL.contains("tasqx next"),
        "{PICK_NEEDS_A_TERMINAL}"
    );
    assert!(
        PICK_NEEDS_A_TERMINAL.contains("tasqx start"),
        "{PICK_NEEDS_A_TERMINAL}"
    );
    Cli::try_parse_from(["tasqx", "next"]).expect("`tasqx next` must parse");
    Cli::try_parse_from(["tasqx", "start", "1"]).expect("`tasqx start <ref>` must parse");
    // And the gate itself: `Caps::PLAIN` and a redirected stream are both
    // refusals, which is the rule this message explains.
    assert!(!tui::is_interactive_with(&Caps::PLAIN, true, true));
    assert!(!tui::is_interactive_with(&plain_ctx().caps, false, true));
}

/// The scrollback `pick` leaves once the alt screen is gone has to NAME
/// the task it started — an interactive session must leave a record of
/// which one — and, since #75, `task.start` names it and what it
/// auto-stopped itself, so the line says each thing ONCE (D124). It named
/// the task twice, and D101's stand-in said the stop twice with two
/// different durations (rule 11).
#[test]
fn the_pick_summary_says_each_thing_once() {
    let started = json!({
        "id": "0199-uuid", "short_id": 48, "title": "Renew the TLS certificate",
        "status": "active", "interval_started": "2026-08-03T10:00:00Z",
        "already_running": false,
        "auto_stopped": [{ "id": "u", "short_id": 49, "tracked": "PT2H23M" }],
    });
    let text = picked_summary(&plain_ctx(), &started, &started, &render::Titles::new());
    assert_eq!(text.matches("#48").count(), 1, "{text}");
    assert_eq!(text.matches("stopped").count(), 1, "{text}");
    assert!(text.contains("Renew the TLS certificate"), "{text}");
    // #205's facts, kept: the displaced task is named, with its time. Its
    // POSITION moved under D126 (e) — the task the command named is the
    // first line under the prompt, and what else moved follows — so the
    // stop line now prints BELOW the card instead of above it. D124 made
    // this summary `start`'s own echo; it orders itself the way `start`
    // does, or the two drift apart again.
    assert!(text.contains("#49") && text.contains("2h"), "{text}");
    assert!(
        text.find("started").unwrap() < text.find("stopped").unwrap(),
        "the displaced task must print BELOW the card (D126 e): {text}"
    );
}

/// Nothing was running: no stop line, and no header naming nothing.
#[test]
fn no_displaced_task_means_no_stop_line_at_all() {
    let started = json!({
        "id": "uuid", "short_id": 128, "title": "Next task",
        "interval_started": "2026-08-03T10:00:00Z", "auto_stopped": [],
    });
    let text = picked_summary(&plain_ctx(), &started, &started, &render::Titles::new());
    assert!(!text.contains("stopped"), "{text}");
    assert!(
        text.contains("#128") && text.contains("Next task"),
        "{text}"
    );
}

/// Pages read at different instants can overlap when a write lands
/// between them; a task is kept once, where it first appeared.
#[test]
fn pages_that_overlap_keep_each_task_once() {
    let pages = vec![
        json!({ "store_empty": false,
                "tasks": [{ "short_id": 1 }, { "short_id": 2, "copy": "first" }] }),
        json!({ "store_empty": true,
                "tasks": [{ "short_id": 2, "copy": "second" }, { "short_id": 3 }] }),
    ];
    assert_eq!(
        merge_pages(pages),
        json!({
            "count": 3,
            "store_empty": false,
            "tasks": [{ "short_id": 1 }, { "short_id": 2, "copy": "first" },
                      { "short_id": 3 }],
        }),
        "the first copy of a task and the first page's `store_empty` survive"
    );
}

/// `--json` must carry the identity of the task that was picked. The method
/// answers `{id, interval_started}` — a UUID and a timestamp — and the ref
/// is the very thing `pick` was asked to determine, so without these two
/// fields the machine-readable answer omits the answer. The method's own
/// keys are passed through untouched beside them.
#[test]
fn the_pick_json_carries_the_chosen_ref_beside_the_methods_own_answer() {
    let started = json!({
        "id": "0199-uuid", "interval_started": "2026-08-03T10:00:00Z",
        "already_running": false,
    });
    let out = pick_result(42, "Ship the freeze", started);
    assert_eq!(out["short_id"], json!(42));
    assert_eq!(out["title"], json!("Ship the freeze"));
    // D128: the exit code is 0 either way now, so the BODY is where a
    // script reads whether a task was started. This call did start one.
    assert_eq!(out["started"], json!(true));
    assert_eq!(out["id"], json!("0199-uuid"));
    assert_eq!(out["interval_started"], json!("2026-08-03T10:00:00Z"));
}

/// D128's `started` answers "did THIS invocation start a task", and
/// `task.start` is idempotent on an already-active one (D105 answers
/// `already_running` and opens no interval). Stamping `started: true`
/// unconditionally made the body assert both at once — unreadable by any
/// script, and a false claim inside a ruling one commit old.
///
/// What this pins is the already-running case specifically: `started`
/// false, the method's own `already_running` passed through untouched, and
/// the identity still present. The general invariant — that the two may
/// never both be true — is pinned on its own below, where no earlier
/// assertion implies it.
#[test]
fn a_restart_of_an_already_running_task_is_not_a_start() {
    let answer = json!({
        "id": "0199-uuid", "already_running": true,
        "interval_started": "2026-08-03T10:00:00Z",
    });
    let out = pick_result(7, "Ship the freeze", answer);
    assert_eq!(
        out["started"],
        json!(false),
        "this invocation started nothing: {out}"
    );
    assert_eq!(
        out["already_running"],
        json!(true),
        "the method's own key is passed through untouched: {out}"
    );
    // The reader still ACTED on #7, so the identity is still there — that
    // is what the dashboard reads, and it is a different question.
    assert_eq!(out["short_id"], json!(7));
}

/// The invariant itself: over every answer `task.start` can give,
/// `pick_result` may never report a start and an already-running task at
/// once. A body claiming both is unreadable — `already_running: true` says
/// no timer opened and `started: true` says one did.
///
/// Its own test, and that separation is the point. In the case-specific
/// test above, `started == false` is asserted first, so this conjunction
/// could never be the FIRST thing to fail: no drift can satisfy the
/// earlier probe and still violate this one. Left there it was a
/// restatement wearing an invariant's words — a sentence claiming a
/// guarantee that nothing could break. Here the conjunction is the only
/// assertion, so it carries its own weight, and the already-running rows
/// are what make it bite.
#[test]
fn pick_result_never_reports_a_start_and_an_already_running_task_at_once() {
    for answer in [
        json!({ "already_running": true, "id": "u", "interval_started": "t" }),
        json!({ "already_running": false, "id": "u", "interval_started": "t" }),
        json!({ "already_running": true, "auto_stopped": [], "status": "active" }),
        // The key absent at all: whatever it defaults to, it may not
        // produce the contradiction.
        json!({ "id": "u", "interval_started": "t" }),
    ] {
        let out = pick_result(7, "Ship the freeze", answer.clone());
        assert!(
            !(out["already_running"] == json!(true) && out["started"] == json!(true)),
            "a body may not claim a start AND an already-running task; \
             answer was {answer}, body was {out}"
        );
    }
}
