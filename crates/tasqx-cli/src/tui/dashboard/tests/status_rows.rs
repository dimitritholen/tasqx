//! The header above the panels and the key strip below them.

use jiff::civil::date;
use model::Sources;
use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{all_panels, all_text, app, caps, dash, draw_at, harbor, key};
use crate::theme;
use crate::tui::dashboard::model::PanelId;
use crate::tui::dashboard::{model, panels, App, KEYS};

/// The footer row, which is the last one the dashboard draws.
fn footer_text(app: &App, w: u16, h: u16) -> String {
    let buf = draw_at(app, w, h, &caps());
    (0..w).map(|x| buf[(x, h - 1)].symbol()).collect()
}

/// A terminal wide enough leaves no binding out of the footer.
///
/// This is the guard the doc comment above `draw_help` already claimed and did
/// not have. The overlay read `KEYS` — twelve rows — while the footer built
/// from a `hints` literal of eight, so `w`, `R` and `g`/`G` were reachable only
/// through `?`: a burndown window nothing on the screen ever mentioned, and a
/// reader who never pressed `?` had no way to learn it existed (D62).
#[test]
fn the_footer_advertises_every_binding_that_fits() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let text = footer_text(&a, 200, 40);
    // Derived from the table, not listed again beside it. A literal here is a
    // second list of the footer's words, which is the exact thing deleting the
    // `hints` literal was for: a hint added to `KEYS` and forgotten here would
    // leave this guard green while the footer withheld it.
    let words: Vec<&str> = KEYS
        .iter()
        .filter_map(|k| k.footer.as_ref())
        .map(|h| h.word)
        .collect();
    assert!(
        words.len() > 10,
        "the table produced almost nothing, so this proves nothing: {words:?}"
    );
    for word in words {
        assert!(
            text.contains(word),
            "the footer withholds {word:?} at 200 columns:\n{text}"
        );
    }
}

/// A footer too narrow for the whole table keeps the three a reader cannot do
/// without, and keeps them because the table ranked them — not because a
/// `Rung::Xs` arm held a second list of strings saying so.
#[test]
fn a_narrow_footer_keeps_the_three_that_matter() {
    let mut a = app();
    a.observe(&all_panels(), false);
    let text = footer_text(&a, 56, 14);
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "a 56-column footer dropped {word:?}:\n{text}"
        );
    }
    // And it is not simply drawing all of them anyway.
    assert!(
        !text.contains("refresh"),
        "56 columns cannot hold every hint, so this proves nothing:\n{text}"
    );
}

/// #228.10: pressing `R` used to write its confirmation into the SAME slot
/// the key legend draws in, so the legend — the only always-visible
/// discoverability the screen has — never returned once the reader had used
/// the toggle at all, because nothing else ever cleared it. The state now
/// lives in its own always-drawn corner, so the legend is never displaced by
/// it, and the state is visible again on the very next frame, not just for
/// the one keypress that changed it.
#[test]
fn toggling_auto_refresh_leaves_the_legend_intact_and_the_state_visible() {
    let mut a = app();
    a.observe(&all_panels(), false);
    assert!(a.auto_refresh(), "the fixture starts with auto-refresh on");

    a.on_key(key(KeyCode::Char('R')));
    assert!(!a.auto_refresh(), "R must toggle the flag");
    assert!(
        a.status_line().is_empty(),
        "R must not write into the transient status slot: {:?}",
        a.status_line()
    );

    let text = footer_text(&a, 200, 40);
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "the legend must survive toggling auto-refresh, missing {word:?}:\n{text}"
        );
    }
    // The state sits on the list's rule (D313), not in the legend.
    let screen = all_text(&draw_at(&a, 200, 40, &caps()));
    assert!(
        screen.contains("auto-refresh off"),
        "the current state must be visible on the very next frame:\n{screen}"
    );

    // And it stays visible with no further keypress at all — the bug was
    // exactly this: nothing else ever ran to bring the legend back.
    let text = footer_text(&a, 200, 40);
    let screen = all_text(&draw_at(&a, 200, 40, &caps()));
    assert!(screen.contains("auto-refresh off"), "{screen}");
    for word in ["keys", "close", "pick"] {
        assert!(
            text.contains(word),
            "missing {word:?} on a later frame:\n{text}"
        );
    }
}

/// Two hints at the same rank make "which survives a narrow footer" a question
/// the table cannot answer, so the order would fall to `sort_by_key`'s
/// stability rather than to a decision anybody made.
#[test]
fn every_footer_hint_has_a_rank_of_its_own() {
    let mut ranks: Vec<u8> = KEYS
        .iter()
        .filter_map(|k| k.footer.as_ref())
        .map(|h| h.rank)
        .collect();
    let total = ranks.len();
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(
        ranks.len(),
        total,
        "two footer hints share a rank: {ranks:?}"
    );
}

/// The strip never offers digits the configuration left out: the panel
/// titles and the narrow rule carry the numbers that work.
#[test]
fn the_footer_does_not_advertise_a_fixed_digit_range() {
    let a = App::new(harbor(), vec![PanelId::Tasks, PanelId::Pulse], 7, true);
    for (w, h) in [(120u16, 36u16), (80, 24), (56, 16)] {
        let text = footer_text(&a, w, h);
        assert!(!text.contains("1-7"), "at {w}x{h}: {text}");
    }
}

/// #200/D62: the header must not set a project name beside counts that are
/// store-wide. `tasqx work · 5 open` on a store with more than one project
/// reads as a claim about `work` when `open` sums every project's tasks — and
/// the PROJECTS panel, built from the same snapshot, gives `work` a different
/// number of open tasks than the header's whole-store total.
#[test]
fn the_header_does_not_pair_a_project_name_with_store_wide_counts() {
    let a = app();
    let text = all_text(&draw_at(&a, 120, 40, &caps()));
    let header = text
        .lines()
        .next()
        .expect("the header is the buffer's first row");
    assert!(
        !header.contains("work"),
        "the header must not name the default project beside store-wide counts:\n{header}"
    );
    assert!(
        header.contains("open"),
        "the header must still show the open count:\n{header}"
    );
}

/// D238: the header counts what waits in triage, apart from the open work it
/// is not yet part of the ranking of.
#[test]
fn the_header_counts_the_proposals_in_triage() {
    let mut d = dash();
    let base = d.status.triage;
    assert_eq!(base, 0, "the fixture holds no proposal");
    let row = |id: i64, status: &str| {
        json!({
            "_rev": 1, "active_since": null, "blocked": false, "completed": null,
            "created": "2026-08-01T09:00:00Z", "due": null, "estimate": null,
            "id": format!("019fd213-0000-7000-8000-{id:012}"),
            "modified": "2026-08-01T09:00:00Z", "priority": null, "project": "work",
            "recurrence": null, "remind": null, "scheduled": null, "short_id": id,
            "status": status, "tags": [], "title": "a proposal", "tracked": "PT0S",
            "urgency": 0.0, "wait": null
        })
    };
    let mut blocked_proposal = row(1, "triage");
    blocked_proposal["blocked"] = json!(true);
    d = model::build(
        Sources {
            tasks: &json!({ "count": 2, "tasks": [blocked_proposal, row(2, "pending")] }),
            summary: &json!({ "groups": [] }),
            projects: &json!({ "count": 0, "projects": [] }),
            events: &json!({ "count": 0, "events": [] }),
            event_limit: 100,
            days: 7,
        },
        "2026-08-05T12:00:00Z".parse().unwrap(),
        date(2026, 8, 5),
    );
    assert_eq!(d.status.triage, 1);
    assert_eq!(
        d.status.blocked, 0,
        "a blocked proposal counts under triage only"
    );
    let th = theme::load("nord", None);
    let text: String = panels::status_line(&d, 200, &th, &caps())
        .iter()
        .map(|s| s.content.to_string())
        .collect();
    assert!(text.contains("1 triage"), "{text}");
}
