//! The search, the scope and the links filter, and the note the cursor keeps
//! through all three.

use super::{all, altgr, app, app_with, at, ch, ctrl, draw, ids, inbox, note, notes, press, row};
use super::{App, Filter, KeyCode, Mode, Outcome, Show};

/// `tasqx notes`' flags are where the screen opens: open notes by
/// default, `--archived`, `--all`, `--links`, and `--search` as the
/// query Esc clears.
#[test]
fn the_flags_set_the_initial_filter() {
    assert_eq!(ids(&app()), [4, 3, 2]);
    let archived = app_with(Filter {
        show: Show::Archived,
        ..Filter::default()
    });
    assert_eq!(ids(&archived), [1]);
    let every = app_with(Filter {
        show: Show::All,
        ..Filter::default()
    });
    assert_eq!(ids(&every), [4, 3, 2, 1]);
    let links = app_with(Filter {
        links: true,
        ..Filter::default()
    });
    assert_eq!(ids(&links), [3]);
    let mut searched = app_with(Filter {
        query: "EXPORTER".to_string(),
        ..Filter::default()
    });
    assert_eq!(ids(&searched), [2], "the search ignores case");
    assert_eq!(searched.on_key(press(KeyCode::Esc)), Outcome::Stay);
    assert_eq!(ids(&searched), [4, 3, 2], "esc clears --search's query");
}

#[test]
fn l_toggles_the_links_only_view() {
    let mut a = app();
    a.on_key(ch('l'));
    assert_eq!(ids(&a), [3]);
    a.on_key(ch('l'));
    assert_eq!(ids(&a), [4, 3, 2]);
}

/// A search keeps the status filter: typing over the open notes never
/// brings an archived one in.
#[test]
fn a_search_never_widens_the_filter() {
    let mut a = app();
    a.on_key(ch('/'));
    for c in "file".chars() {
        a.on_key(ch(c));
    }
    assert!(ids(&a).is_empty(), "{:?}", ids(&a));
    for _ in 0..4 {
        a.on_key(press(KeyCode::Backspace));
    }
    assert_eq!(ids(&a), [4, 3, 2], "an empty query showed archived notes");
}

/// #168: AltGr arrives as Ctrl and Alt together, and types its character in
/// the search. Ctrl alone stays a chord, and in the list so does the pair.
#[test]
fn an_altgr_character_types_in_the_search_and_a_ctrl_chord_does_not() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    for c in "@\\{}[]|\u{20ac}\u{15b}".chars() {
        a.on_key(altgr(c));
    }
    assert_eq!(a.ls.query, "@\\{}[]|\u{20ac}\u{15b}");
    a.on_key(ctrl('x'));
    assert_eq!(a.ls.query.chars().count(), 9, "ctrl-x was typed");
    a.on_key(ctrl('u'));
    assert_eq!(a.ls.query, "");
    assert!(matches!(a.on_key(ctrl('c')), Outcome::Quit));
    let mut a = app();
    a.on_key(altgr('/'));
    assert_eq!(
        a.ls.mode,
        Mode::List,
        "a chord in the list opened the search"
    );
}

/// D320: a query that matches nothing is quoted with the keys that recover,
/// and taking it back returns to the same row.
#[test]
fn a_query_that_matches_nothing_says_how_to_get_back() {
    for (w, h) in [(40, 12), (56, 16), (80, 24)] {
        let mut a = app();
        a.observe(w, h);
        a.on_key(press(KeyCode::Char('j')));
        let on = a.selected().unwrap().id.clone();
        a.on_key(press(KeyCode::Char('/')));
        for c in "zzqx".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
        let text = all(&draw(&a, w, h));
        for want in [
            "Nothing matches \"zzqx\".",
            "ctrl-w",
            "show all 3 open notes",
        ] {
            assert!(text.contains(want), "{w}: no {want}\n{text}");
        }
        a.on_key(press(KeyCode::Enter));
        let text = all(&draw(&a, w, h));
        assert!(text.contains("applied \u{b7} 0 of 3"), "{text}");
        assert!(text.contains("esc") && !text.contains("ctrl-w"), "{text}");
        a.on_key(press(KeyCode::Esc));
        assert_eq!(a.selected().unwrap().id, on, "the place was lost");
    }
}

/// With a filter applied the strip keeps the way out of it, what Enter does
/// and the way out of the screen, down to the smallest window (D320).
#[test]
fn an_applied_filter_keeps_esc_clear_in_the_strip() {
    for w in [40, 56, 80, 120] {
        let mut a = app();
        a.observe(w, 16);
        a.on_key(press(KeyCode::Char('/')));
        a.on_key(press(KeyCode::Char('e')));
        a.on_key(press(KeyCode::Enter));
        let bar = row(&draw(&a, w, 16), 15);
        for want in ["enter open", "esc clear", "q quit"] {
            assert!(bar.contains(want), "{w}: {bar}");
        }
        a.on_key(press(KeyCode::Esc));
        let bar = row(&draw(&a, w, 16), 15);
        assert!(!bar.contains("clear") && !bar.contains("/ edit"), "{bar}");
    }
}

/// The place remembered under a query that matches nothing follows its note,
/// not its row, when the list is read again (#70).
#[test]
fn a_reload_under_an_empty_search_returns_to_the_same_note() {
    let mut a = app();
    a.on_key(ch('j'));
    assert_eq!(a.selected().unwrap().short_id, 3);
    for c in "/zzqx".chars() {
        a.on_key(ch(c));
    }
    assert!(a.selected().is_none());
    // As many notes, in another order.
    let mut fresh = notes();
    fresh.reverse();
    a.reload(fresh);
    a.on_key(ctrl('u'));
    assert_eq!(a.selected().unwrap().short_id, 3);
}

/// With nothing on screen to act on, the strip offers no key that acts.
#[test]
fn an_empty_list_offers_no_action() {
    let (_, text) = at(
        inbox(),
        120,
        36,
        &[KeyCode::Char('/'), KeyCode::Char('%'), KeyCode::Enter],
    );
    let bar = text.lines().last().unwrap();
    for word in ["open", "archive", "task", "memory", "remove"] {
        assert!(!bar.contains(word), "{bar}");
    }
    assert!(bar.contains("clear") && bar.contains("quit"), "{bar}");
}

/// Notes #14 and #13 hold a link and #12 does not; the query `cat` matches
/// all three and `catx` only #13.
fn cats() -> App {
    let link = "https://example.com";
    let notes = vec![
        note(14, &format!("cat {link}"), "open", None),
        note(13, &format!("catx {link}"), "open", None),
        note(12, "cat", "open", None),
    ];
    let mut a = App::new(notes, Filter::default(), true);
    a.observe(100, 24);
    a
}

fn on(a: &App) -> i64 {
    a.selected().expect("a selected note").short_id
}

/// The query and the links filter are one selection. The search went back to
/// #12, which the links filter then took out, so the cursor left #13 while
/// #13 still matched.
#[test]
fn a_broader_search_keeps_the_note_that_still_matches() {
    let mut a = cats();
    a.on_key(ch('G'));
    assert_eq!(on(&a), 12);
    for c in "/catxyz".chars() {
        a.on_key(ch(c));
    }
    a.on_key(press(KeyCode::Enter));
    a.on_key(ch('l'));
    a.on_key(ch('/'));
    a.on_key(press(KeyCode::Backspace));
    a.on_key(press(KeyCode::Backspace));
    assert_eq!((ids(&a), on(&a)), (vec![13], 13));
    a.on_key(press(KeyCode::Backspace));
    assert_eq!((ids(&a), on(&a)), (vec![14, 13], 13));
}

/// A note the links filter hides is remembered like one a query drops, and
/// moving makes the note shown the reader's own.
#[test]
fn l_twice_returns_to_the_note_it_hid() {
    let mut a = cats();
    a.on_key(ch('G'));
    a.on_key(ch('l'));
    assert_eq!((ids(&a), on(&a)), (vec![14, 13], 14));
    a.on_key(ch('l'));
    assert_eq!(on(&a), 12);
    a.on_key(ch('l'));
    a.on_key(ch('j'));
    a.on_key(ch('l'));
    assert_eq!(on(&a), 13);
}

/// A note a write took out of the list is not the reader's any more: undoing
/// that elsewhere never moves the cursor off the note that took its row.
#[test]
fn a_note_that_left_the_list_does_not_take_the_cursor_back() {
    let mut a = app();
    a.on_key(ch('j'));
    assert_eq!(on(&a), 3);
    let mut gone = notes();
    gone[1] = note(3, "read https://example.com", "archived", None);
    a.reload(gone);
    assert_eq!(on(&a), 2);
    a.reload(notes());
    assert_eq!(on(&a), 2);
}
