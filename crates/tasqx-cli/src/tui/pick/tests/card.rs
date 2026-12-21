//! The card enter opens.

use ratatui::crossterm::event::KeyCode;
use serde_json::{json, Value};

use super::{all_text, app, caps, draw, line_at, now, press, task, uid};
use crate::theme::{self, Ctx};
use crate::tui::list::Mode;
use crate::tui::pick::App;
use crate::{render, tui};

/// The card is read once per task, and Esc goes back to the row it came from.
#[test]
fn the_card_is_asked_for_once_and_esc_returns_to_its_row() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.wanted().map(|r| r.short_id), Some(43));
    a.set_detail(
        &uid(43),
        Ok(task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[])),
    );
    assert!(a.wanted().is_none());
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(a.mode(), Mode::List, "q on the card goes back, not out");
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(
        a.wanted().map(|r| r.short_id),
        Some(47),
        "a different row wants its own card"
    );
}

/// Enter shows `show`'s card for the task: the same rail and rows `tasqx show`
/// prints (D122), rendered at the screen's width less its one-cell lead and
/// one-cell margin — to the cell. A card drawn one cell wider or narrower is
/// caught: the fixtures put a fact exactly on the edge where `show` stops
/// pairing two facts on a line, and the loop asserts that edge is really
/// there, so the test cannot go vacuous by the fixture drifting off it.
#[test]
fn the_card_is_shows_card() {
    let card_at = |t: &Value, cols: usize| -> Vec<String> {
        let ctx = Ctx::new(theme::load("nord", None), caps()).with_cols(cols);
        render::task_detail(&ctx, t, now())
            .lines()
            .map(|l| {
                tui::painted_line(l)
                    .spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    };
    let (mut narrower, mut wider) = (false, false);
    for len in 40..70 {
        let tag = "t".repeat(len);
        let t = task(42, "Ship", "work.tasqx", "H", 11.8, &[tag.as_str()]);
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.set_detail(&uid(42), Ok(t.clone()));
        let buf = draw(&a, 100, 24);
        let want = card_at(&t, 98);
        for (i, l) in want.iter().enumerate() {
            let got: String = line_at(&buf, i as u16).chars().skip(1).collect();
            assert_eq!(&got, l, "tag of {len}, line {i}");
        }
        narrower |= card_at(&t, 97) != want;
        wider |= card_at(&t, 99) != want;
    }
    assert!(
        narrower && wider,
        "no fixture sits on the pairing edge, so a one-cell drift would pass"
    );
    assert!(
        all_text(&draw(&app_with_card(), 100, 24)).contains("▌"),
        "no rail"
    );

    // A task that is gone by the time the key arrives says so on the card.
    let mut a = app_with_card();
    a.set_detail(&uid(42), Err("#42 is gone".into()));
    assert!(all_text(&draw(&a, 100, 24)).contains("#42 is gone"));
}

fn app_with_card() -> App {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(42), Ok(task(42, "Ship", "w", "H", 11.8, &[])));
    a
}

/// A card longer than the screen scrolls, and the bar says where the reader is.
#[test]
fn a_long_card_scrolls_and_says_where_it_is() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..40)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    a.set_detail(&uid(42), Ok(t));
    a.observe(100, 12);
    let top = all_text(&draw(&a, 100, 12));
    assert!(top.contains("1–10 of"), "{top}");
    a.on_key(press(KeyCode::Char('j')));
    let next = line_at(&draw(&a, 100, 12), 11);
    assert!(next.contains("2–11 of"), "{next}");
    a.on_key(press(KeyCode::Char('G')));
    a.on_key(press(KeyCode::Char('j')));
    let end = line_at(&draw(&a, 100, 12), 11);
    let total: usize = end.rsplit(' ').next().unwrap().parse().unwrap();
    assert!(
        end.contains(&format!("of {total}")) && end.contains(&format!("–{total}")),
        "{end}"
    );
}

/// The card's position is a number too: at 44 columns it must not be cut
/// to `1–10 of 1` by the hints beside it.
#[test]
fn the_card_position_stays_whole_on_a_narrow_terminal() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..8)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    a.set_detail(&uid(42), Ok(t));
    a.observe(44, 12);
    let bar = line_at(&draw(&a, 44, 12), 11);
    let total = a.card().len();
    assert!(bar.ends_with(&format!("1–10 of {total}")), "{bar}");
}

/// A card is read each time it is opened, so one that failed is tried again
/// and one left open does not go stale behind a list the reader moved on in.
#[test]
fn the_card_is_read_again_each_time_it_opens() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(42), Err("#42 could not be read".into()));
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(
        a.wanted().map(|r| r.short_id),
        Some(42),
        "a failed read is never retried"
    );
}

/// A card that fits the screen has nothing to scroll: the bar names only
/// `s` and the way back (D62: only live keys).
#[test]
fn a_card_that_fits_offers_no_scrolling_keys() {
    let a = app_with_card();
    let bar = line_at(&draw(&a, 100, 24), 23);
    for dead in ["scroll", "page", "ends"] {
        assert!(
            !bar.contains(dead),
            "{dead:?} offered on a card that fits: {bar}"
        );
    }
    assert!(bar.contains("s start") && bar.contains("esc back"), "{bar}");
}

/// A card longer than the screen says which key scrolls it, at every width it
/// draws: the position alone (`1–22 of 86`) says there is more and not how to
/// reach it.
#[test]
fn a_scrolling_card_always_says_what_scrolls_it() {
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["annotations"] = json!((0..40)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect::<Vec<_>>());
    for w in [40u16, 60, 100] {
        let mut a = app();
        a.on_key(press(KeyCode::Enter));
        a.set_detail(&uid(42), Ok(t.clone()));
        a.observe(w, 12);
        let bar = line_at(&draw(&a, w, 12), 11);
        assert!(bar.contains("j/k scroll"), "at {w}: {bar}");
        assert!(bar.contains("esc back"), "at {w}: {bar}");
    }
}

/// #36: the card is painted once per (task, rev, width), not on every frame.
/// A draw asks for it up to four times (scroll limit, key table, position,
/// body), and each ask used to run `render::task_detail` again. The same
/// `Rc` back is the proof it was not rebuilt; a new rev, a new width, or a
/// re-read through `set_detail` each build it afresh, and the new card is the
/// one drawn.
#[test]
fn the_card_is_built_once_per_task_rev_and_width() {
    let mut a = app();
    a.on_key(press(KeyCode::Enter));
    let mut t = task(42, "Ship", "w", "H", 11.8, &[]);
    t["_rev"] = json!(3);
    a.set_detail(&uid(42), Ok(t.clone()));
    let first = a.card();
    draw(&a, 100, 24);
    a.observe(100, 24);
    assert!(
        std::rc::Rc::ptr_eq(&first, &a.card()),
        "a redraw at the same width rebuilt the card"
    );

    a.observe(80, 24);
    let narrower = a.card();
    assert!(
        !std::rc::Rc::ptr_eq(&first, &narrower),
        "a resize kept the old card"
    );
    assert!(all_text(&draw(&a, 80, 24)).contains("rev"));

    t["_rev"] = json!(4);
    t["title"] = json!("Ship it twice");
    a.set_detail(&uid(42), Ok(t));
    assert!(
        !std::rc::Rc::ptr_eq(&narrower, &a.card()),
        "a re-read kept the old card"
    );
    assert!(
        all_text(&draw(&a, 80, 24)).contains("Ship it twice"),
        "the card drawn is not the one the store sent last"
    );
}
