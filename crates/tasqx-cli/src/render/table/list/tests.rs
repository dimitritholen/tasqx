//! An empty list, and a cut one.

use super::*;
use serde_json::{json, Value};

use crate::render::test_support::*;
use crate::theme;
use crate::theme::{Caps, Ctx};

/// #233.1: a genuinely fresh store (never held a task) must not answer
/// `list` with the same bare "No tasks." a filter that matched nothing
/// gets — the two are indistinguishable dead ends otherwise, and this is
/// every user's very first command.
#[test]
fn task_table_on_a_genuinely_empty_store_names_the_onboarding_commands() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let empty_store = json!({ "tasks": [], "count": 0, "total": 0, "store_empty": true });
    let out = task_table(&ctx, &empty_store, crate::clock::now());
    assert!(out.contains("tasqx init"), "{out:?}");
    assert!(out.contains("tasqx add"), "{out:?}");
    assert!(out.contains("tasqx manual"), "{out:?}");

    // A filter that matched nothing on a non-empty store keeps the plain
    // empty-result phrasing — the onboarding hint would be misleading
    // there. #229 item 1 aligned this wording with `report`'s.
    let filtered_empty = json!({ "tasks": [], "count": 0, "total": 0, "store_empty": false });
    let out2 = task_table(&ctx, &filtered_empty, crate::clock::now());
    assert_eq!(out2, "No matching tasks.\n");
}

/// #229 item 1: `task_table` (`list`, `watch`) said "No tasks." while
/// `report` said "No matching tasks." for the identical situation — an
/// empty result set from a read verb, filtered or not. One phrasing
/// across the read verbs, matching what `report` already used.
#[test]
fn an_empty_task_table_matches_reports_empty_phrasing() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let text = task_table(&ctx, &json!({ "tasks": [] }), crate::clock::now());
    assert_eq!(
        text, "No matching tasks.\n",
        "list/watch's empty phrasing must match report's: {text:?}"
    );
}

/// Finding #4 (audit-2026-09): `tasqx list +nosuchtag` answered only "No
/// tasks." — indistinguishable from "nothing is pending" — while D55
/// already drew this exact distinction for `pick` (DESIGN.md:1554): "the
/// empty-set one quotes the filter back". `task_table` itself is unchanged
/// for every caller with no single filter string to name.
#[test]
fn an_empty_list_with_a_filter_quotes_it_back() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let empty = json!({ "tasks": [], "count": 0 });

    let out = task_table_filtered(&ctx, &empty, crate::clock::now(), Some("+nosuchtag"));
    assert!(
        out.contains("+nosuchtag"),
        "the filter must be quoted back: {out:?}"
    );

    // The unfiltered caller (task_table itself) is untouched.
    assert_eq!(
        task_table(&ctx, &empty, crate::clock::now()),
        "No matching tasks.\n"
    );
}

/// #1126: a page the engine cut (D110's 100 rows) said "100 tasks" and gave no
/// hint that more matched. Cut, the head says "100 of 150 tasks" and a footer
/// names the flags `list` really has; uncut, the output is what it always was.
fn page_of(n: i64, total: i64) -> Value {
    let tasks: Vec<Value> = (1..=n)
        .map(|i| task_json(i, &format!("task {i}"), "work", "", &[]))
        .collect();
    let next = if total > n { json!(n) } else { Value::Null };
    json!({ "tasks": tasks, "count": n, "total": total, "next_offset": next })
}

#[test]
fn a_cut_list_says_so_in_the_head_and_names_the_flags_for_the_rest() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = page_of(100, 150);
    let out = task_table_filtered(&ctx, &result, crate::clock::now(), Some("+work"));
    assert!(
        out.lines().next().unwrap().contains("100 of 150 tasks"),
        "{out}"
    );
    let foot = cut_footer(&ctx, &result, Some("+work"), &[], &[]);
    assert_eq!(
        foot,
        "50 more match. Next page: tasqx list +work --offset 100 · all of them: --limit 150\n"
    );
    let sorted = cut_footer(
        &ctx,
        &result,
        Some("a b"),
        &["due".into(), "-urgency".into()],
        &[],
    );
    assert!(
        sorted.contains("tasqx list 'a b' --sort due,-urgency --offset 100"),
        "{sorted}"
    );
}

#[test]
fn an_uncut_list_is_unchanged_and_has_no_footer() {
    let ctx = Ctx::new(theme::default_theme(), Caps::PLAIN);
    let result = page_of(50, 50);
    let out = task_table_filtered(&ctx, &result, crate::clock::now(), Some("+work"));
    let head = out.lines().next().unwrap();
    assert!(
        head.contains("50 tasks") && !head.contains(" of "),
        "{head}"
    );
    assert_eq!(cut_footer(&ctx, &result, Some("+work"), &[], &[]), "");
}
