//! The header line: the filter, the query and the count.

use ratatui::crossterm::event::KeyCode;
use serde_json::json;

use super::{
    all_text, app, app_of, app_tasks, app_with, ascii, draw, line_at, press, search, task, typed,
};
use crate::render;
use crate::tui::pick::App;

/// Rule 8 on the header: the filter that was asked, and the facts the reader
/// cannot count at a glance — not `4/4`.
#[test]
fn the_header_names_the_filter_and_what_the_set_holds() {
    let mut late = task(63, "Renew the certificate", "infra", "H", 18.1, &[]);
    late["due"] = json!("2026-09-08T00:00:00Z");
    let mut running = task(62, "Write notes", "work", "M", 3.0, &[]);
    running["status"] = json!("active");
    let head = line_at(&draw(&app_of(vec![late, running]), 100, 12), 0);
    for needle in ["pick", "@working", "2 tasks", "1 overdue", "#62 running"] {
        assert!(head.contains(needle), "{needle:?} missing: {head}");
    }
    assert!(!head.contains("2/2"), "{head}");
}

/// The query sits on the header line with how much it kept, so the list does
/// not move when a search opens, and an empty result says so in words.
#[test]
fn the_query_and_the_match_count_are_drawn_on_the_header() {
    let mut a = app();
    search(&mut a, "api");
    let buf = draw(&a, 100, 12);
    let head = line_at(&buf, 0);
    assert!(
        head.contains("/ api") && head.contains("3 of 4 match"),
        "{head}"
    );
    assert!(line_at(&buf, 3).contains("42") || all_text(&buf).contains("47"));
    typed(&mut a, "zz");
    let text = all_text(&draw(&a, 100, 12));
    assert!(text.contains("0 of 4 match"), "{text}");
    assert!(text.contains("Nothing matches"), "{text}");
}

/// The count on a search header is a number, and a number never gives way
/// (rule 2): at 40 columns the filter goes first and then the query, but
/// `1 of 4 match` stays whole.
#[test]
fn the_search_header_keeps_its_count_whole_on_a_narrow_terminal() {
    let mut a = app();
    search(&mut a, "draft readme quick");
    let head = line_at(&draw(&a, 40, 12), 0);
    assert!(head.contains("1 of 4 match"), "{head}");
    // And under an empty result the query is cut with an ellipsis, not the
    // sentence around it, nor mid-word by the frame.
    typed(&mut a, "zzz");
    let msg = line_at(&draw(&a, 40, 12), 2);
    assert!(msg.contains('…') && msg.ends_with("\"."), "{msg}");
}

/// The search bar has no glyph an ASCII terminal cannot draw.
#[test]
fn the_search_bar_degrades_to_ascii() {
    let mut a = app_with(app_tasks(), ascii(), "nord");
    a.on_key(press(KeyCode::Char('/')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(bar.is_ascii(), "{bar}");
}

/// Review round 1: under a query the list is ranked by how well each task
/// matches, so the heading says that rather than `by urgency`.
#[test]
fn the_heading_says_by_match_while_a_query_ranks_the_list() {
    let mut a = app();
    let heading = |a: &App| line_at(&draw(a, 100, 24), 2);
    assert!(heading(&a).ends_with("by urgency"), "{}", heading(&a));
    search(&mut a, "api");
    assert!(heading(&a).ends_with("by match"), "{}", heading(&a));
    a.on_key(press(KeyCode::Enter));
    assert!(heading(&a).ends_with("by match"), "{}", heading(&a));
    a.on_key(press(KeyCode::Esc));
    assert!(heading(&a).ends_with("by urgency"), "{}", heading(&a));
}

/// Typing and applied are told apart in words and by the caret, so a frame
/// without any colour still says which one it is (task #70).
#[test]
fn an_applied_filter_says_so_and_carries_no_caret() {
    for w in [56, 80, 120] {
        let mut a = app();
        search(&mut a, "api");
        let head = line_at(&draw(&a, w, 16), 0);
        assert!(head.contains("/ api▏   3 of 4 match"), "{head}");
        assert!(!head.contains("applied"), "{head}");
        a.on_key(press(KeyCode::Enter));
        let head = line_at(&draw(&a, w, 16), 0);
        assert!(
            head.contains("/ api   filter applied · 3 of 4"),
            "{w}: {head}"
        );
        assert!(!head.contains('▏'), "{head}");
        // `/` edits the same query, from its end.
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "x");
        assert_eq!(a.ls.query, "apix");
    }
}

/// The header keeps the row's margin cell at the right, however long the
/// query: the count does not touch the window's edge.
#[test]
fn the_search_header_leaves_the_right_margin_clear() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    for _ in 0..60 {
        typed(&mut a, "a");
        for applied in [false, true] {
            if applied {
                a.on_key(press(KeyCode::Enter));
            }
            for w in [40, 56] {
                let head = line_at(&draw(&a, w, 16), 0);
                assert!(render::width(&head) < w as usize, "{w}: {head}");
                assert!(head.contains("of 4"), "{w}: {head}");
            }
        }
        a.on_key(press(KeyCode::Char('/')));
    }
}

/// A query too long for the row gives up its head, never the state word.
#[test]
fn a_long_applied_query_keeps_its_state_and_its_count() {
    let mut a = app();
    search(&mut a, "draft readme quickstart");
    a.on_key(press(KeyCode::Enter));
    let head = line_at(&draw(&a, 40, 12), 0);
    assert!(head.contains("applied · 1 of 4"), "{head}");
    assert!(head.contains('…'), "{head}");
}

/// A query is measured in the cells ratatui draws (D312's rule): a lam-alef
/// pair is two there and one to `unicode-width`, so a long Arabic query hid the
/// state and the count, or panicked while it was being cut. Neither state may
/// lose its caret, its words or its count, whatever is typed.
#[test]
fn a_query_in_any_script_keeps_the_caret_the_state_and_the_count() {
    for piece in ["لا", "中文", "é", "a", "👩‍🚀"] {
        for n in [1, 9, 19, 20, 27, 28, 33, 60] {
            let query = piece.repeat(n);
            let mut a = app();
            search(&mut a, &query);
            for w in [40, 56, 80] {
                let kept = a.matches().len();
                let what = format!("{piece:?} x {n} at {w}");
                let text = all_text(&draw(&a, w, 16));
                let head = text.lines().next().unwrap();
                assert!(head.contains('▏'), "{what}: {head}");
                assert!(
                    head.ends_with(&format!("{kept} of 4 match")),
                    "{what}: {head}"
                );
                let mut b = app();
                search(&mut b, &query);
                b.on_key(press(KeyCode::Enter));
                let text = all_text(&draw(&b, w, 16));
                let head = text.lines().next().unwrap();
                assert!(
                    head.ends_with(&format!("applied · {kept} of 4")),
                    "{what}: {head}"
                );
                if kept == 0 {
                    let said = text.lines().nth(2).unwrap();
                    assert!(said.ends_with("\"."), "{what}: {said}");
                    assert!(text.contains("esc   show all 4 tasks"), "{what}: {text}");
                }
            }
        }
    }
}
