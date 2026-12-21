//! What a week counts.

use super::*;
use jiff::ToSpan;

use crate::chart::test_support::{anchor, ev, member_status, result};
use crate::chart::throughput_draw::render_throughput;
use crate::theme::Ctx;

#[test]
fn throughput_buckets_add_and_done_by_iso_week() {
    // Week 29 (Mon 2026-07-13): 2 adds, 1 done.
    // Week 28 (2026-07-06..12): 1 add, 2 done.
    let evs = vec![
        ev("add", "2026-07-13T09:00:00Z", "a"),
        ev("add", "2026-07-14T09:00:00Z", "b"),
        ev("done", "2026-07-15T09:00:00Z", "a"),
        ev("add", "2026-07-07T09:00:00Z", "c"),
        ev("done", "2026-07-08T09:00:00Z", "c"),
        ev("done", "2026-07-09T09:00:00Z", "d"),
        // an ignored op
        ev("modify", "2026-07-13T10:00:00Z", "a"),
    ];
    let members = [
        member_status("a", (2026, 7, 13), "done"),
        member_status("b", (2026, 7, 14), "pending"),
        member_status("c", (2026, 7, 7), "done"),
        member_status("d", (2026, 6, 1), "done"),
    ];
    let buckets = throughput(&result(evs), &members, 3, anchor());
    assert_eq!(buckets.len(), 3);
    // newest last
    let w29 = buckets.last().unwrap();
    assert_eq!(w29.iso_week, 29);
    assert_eq!(w29.added, 2);
    assert_eq!(w29.done, 1);
    assert_eq!(w29.net(), 1);
    let w28 = &buckets[buckets.len() - 2];
    assert_eq!(w28.iso_week, 28);
    assert_eq!(w28.added, 1);
    assert_eq!(w28.done, 2);
    assert_eq!(w28.net(), -1);
    // oldest (week 27) empty
    assert_eq!(buckets[0].added, 0);
    assert_eq!(buckets[0].done, 0);
}

/// #162: a filtered `report --html` handed its throughput chart the
/// UNSCOPED `event.list` result, so a report scoped to one project drew
/// bars for the whole store — a zero-match filter still showed a
/// full-height chart. `members` (mirroring `burndown_scopes_to_members`)
/// is the fix: an event for a task outside the scoped export must not
/// move a bar. An id absent from `members` has no entry in `status_of` at
/// all, which is what actually excludes it (see `throughput`'s doc
/// comment) — there is no separate "unfiltered" mode any more; the
/// terminal `chart throughput` command gets the same exclusion by simply
/// passing the full store's own membership.
#[test]
fn throughput_scopes_to_members() {
    let evs = vec![
        ev("add", "2026-07-13T09:00:00Z", "a"),
        ev("add", "2026-07-13T09:00:00Z", "x"), // not a member
        ev("done", "2026-07-14T09:00:00Z", "a"),
        ev("done", "2026-07-14T09:00:00Z", "x"), // not a member
    ];
    let members = [member_status("a", (2026, 7, 1), "done")];
    let scoped = throughput(&result(evs.clone()), &members, 3, anchor());
    let w29 = scoped.last().unwrap();
    assert_eq!(
        w29.added, 1,
        "the non-member's add must not count: {scoped:?}"
    );
    assert_eq!(
        w29.done, 1,
        "the non-member's done must not count: {scoped:?}"
    );

    // Both in scope: both count.
    let both_members = [
        member_status("a", (2026, 7, 1), "done"),
        member_status("x", (2026, 7, 1), "done"),
    ];
    let unfiltered = throughput(&result(evs), &both_members, 3, anchor());
    let w29u = unfiltered.last().unwrap();
    assert_eq!(w29u.added, 2, "every in-scope member's event must count");
    assert_eq!(w29u.done, 2, "every in-scope member's event must count");
}

/// #164 mirror: `chart throughput`'s `added` column must exclude a task
/// whose CURRENT status is cancelled, matching D24's exclusion (`report`
/// already does this) — otherwise `throughput --weeks 520`'s added sum
/// counts every task ever created, cancelled included, while `report`
/// excludes them and the two numbers can never agree.
#[test]
fn throughput_added_excludes_a_task_that_is_currently_cancelled() {
    let evs = vec![
        ev("add", "2026-07-13T09:00:00Z", "a"),
        ev("add", "2026-07-13T09:00:00Z", "b"),
    ];
    let members = [
        member_status("a", (2026, 7, 13), "pending"),
        member_status("b", (2026, 7, 13), "cancelled"),
    ];
    let buckets = throughput(&result(evs), &members, 1, anchor());
    let added: u32 = buckets.iter().map(|b| b.added).sum();
    assert_eq!(
        added, 1,
        "a cancelled task must not inflate `added`, matching report's D24 default"
    );
}

/// #234 item 4: `chart throughput --weeks 1` must not label a single
/// partial week's rate "4-wk velocity" — the 4-week figure must come from
/// the last four COMPLETE ISO weeks, independent of the display window.
/// Reproduced here at the `render_throughput` level against the CURRENT
/// signature, which derives velocity from whatever `buckets` it was
/// handed — so a 1-bucket window makes "4-wk" a lie.
#[test]
fn throughput_four_week_velocity_is_independent_of_the_display_window() {
    // Four complete weeks of history (2 done/week), then a 5th (current,
    // partial) week with a burst of 10 done — done/wk over the real last
    // four complete weeks is 2.0, not whatever a 1-week window would say.
    // `anchor()` is a Monday, so `anchor - 7*k` lands on the Monday of the
    // ISO week `k` weeks earlier — arithmetic, not a formatted day-of-month
    // that could run negative.
    let mut evs = Vec::new();
    let mut members = Vec::new();
    for w in 0..4u32 {
        let week_monday = anchor().saturating_sub(((7 * (4 - w)) as i64).days());
        for i in 0..2u32 {
            let id = format!("w{w}-{i}");
            let d = week_monday.saturating_add((i as i64).days());
            evs.push(ev("done", &format!("{d}T09:00:00Z"), &id));
            members.push(member_status(&id, (2026, 6, 1), "done"));
        }
    }
    for i in 0..10 {
        let id = format!("current-{i}");
        evs.push(ev("done", "2026-07-13T09:00:00Z", &id));
        members.push(member_status(&id, (2026, 7, 13), "done"));
    }
    let ctx = Ctx::new(crate::theme::default_theme(), crate::theme::Caps::PLAIN);
    let one_week = throughput(&result(evs.clone()), &members, 1, anchor());
    let velocity = velocity_4wk(&result(evs), &members, anchor());
    let out = render_throughput(&ctx, &one_week, velocity, false);
    assert!(
        out.contains("4-wk velocity 2.0 done/wk"),
        "the 4-wk figure must reflect the last 4 COMPLETE weeks (2.0/wk), \
         not the single partial week on screen: {out:?}"
    );
}
