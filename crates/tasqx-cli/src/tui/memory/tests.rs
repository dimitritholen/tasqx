//! The memory browser as a reader uses it: its keys, its list and its reader.

use super::body::lead_of;
use super::keys::{DETAIL_KEYS, LIST_KEYS};
use super::*;
use crate::tui::browser::testing::{all, altgr, assert_slate, ctrl, press, row};
use crate::tui::browser::SEARCH_KEYS;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

fn doc(id: &str, title: &str, project: Option<&str>, preview: &str) -> Doc {
    Doc::new(
        id,
        title,
        project,
        Some("docs/notes.md"),
        "2d ago".to_string(),
        "9 Sep".to_string(),
        preview,
    )
}

fn app() -> App {
    let mut a = App::new(
        vec![
            doc(
                "a",
                "Deploy checklist",
                Some("infra"),
                "Run the smoke tests first.",
            ),
            doc(
                "b",
                "Release notes style",
                Some("website"),
                "Write them for users.",
            ),
            doc(
                "c",
                "qore-subscription-create",
                None,
                "How to create a webhook deploy.",
            ),
            doc(
                "d",
                "Oncall handbook",
                Some("infra"),
                "Who to page, and when.",
            ),
        ],
        true,
    );
    a.observe(120, 30);
    a
}

fn typed(a: &mut App, text: &str) {
    for c in text.chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
}

fn draw(a: &App, w: u16, h: u16) -> Buffer {
    crate::tui::list::draw(w, h, |th, caps, f| render(a, th, caps, f))
}

/// The count on the search line is a number and never gives way (rule 2),
/// on this screen as on `pick`: one function fits both (D124).
#[test]
fn the_search_count_stays_whole_on_a_narrow_terminal() {
    let mut a = app();
    a.observe(MIN_WIDTH, 12);
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "deploy checklist smoke tests");
    let head = row(&draw(&a, MIN_WIDTH, 12), 0);
    let n = a.ls.matches.len();
    assert!(head.contains(&format!("{n} of 4 match")), "{head}");
}

/// The body's position is a number too, and the hints give way to it.
#[test]
fn the_body_position_stays_whole_on_a_narrow_terminal() {
    let mut a = app();
    let long: String = (0..40).map(|n| format!("paragraph {n}\n\n")).collect();
    a.set_body("a", &long);
    a.on_key(press(KeyCode::Enter));
    // 44 columns: narrow enough that the doc's four hints and its
    // position cannot both fit, which is the competition this is about.
    a.observe(44, 12);
    let bar = row(&draw(&a, 44, 12), 11);
    let total = a.detail_len();
    assert!(bar.trim_end().ends_with(&format!("of {total}")), "{bar}");
}

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let mut a = app();
    a.observe(39, 11);
    let text = all(&draw(&a, 39, 11));
    assert!(
        text.contains("window too small") && text.contains("39x11 · needs 40x12"),
        "{text}"
    );
    assert!(!all(&draw(&a, 40, 12)).contains("too small"));
}

/// #36: a body is wrapped once per (doc, width), not on every ask: the
/// same `Rc` back across frames, a fresh layout for a new width, and a
/// body read again through `set_body` is the one drawn.
#[test]
fn a_body_is_wrapped_once_per_doc_and_width() {
    let mut a = app();
    a.set_body("a", "first body");
    a.on_key(press(KeyCode::Enter));
    a.observe(80, 20);
    let w = a.detail_width();
    let first = a.body_lines(w);
    draw(&a, 80, 20);
    assert!(
        Rc::ptr_eq(&first, &a.body_lines(w)),
        "a redraw re-wrapped the body"
    );
    assert!(
        !Rc::ptr_eq(&first, &a.body_lines(w - 10)),
        "a new width reused the old wrap"
    );
    a.set_body("a", "second body");
    assert!(
        all(&draw(&a, 80, 20)).contains("second body"),
        "a re-read was not drawn"
    );
}

#[test]
fn j_k_and_the_arrows_move_and_stop_at_the_ends() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.selected().unwrap().id, "a", "k at the top stays put");
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.selected().unwrap().id, "c");
    a.on_key(press(KeyCode::Char('G')));
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(a.selected().unwrap().id, "d", "j at the bottom stays put");
    a.on_key(press(KeyCode::Up));
    assert_eq!(a.selected().unwrap().id, "c");
}

/// `/` is the only way into the query, and once there every letter is a
/// letter: `j` types j and `q` types q rather than moving or quitting.
#[test]
fn slash_opens_the_search_where_j_and_q_are_letters() {
    let mut a = app();
    assert!(!a.on_key(press(KeyCode::Char('/'))));
    assert_eq!(a.ls.mode, Mode::Search);
    typed(&mut a, "jq");
    assert_eq!(a.ls.query, "jq");
    assert_eq!(a.ls.mode, Mode::Search, "q must not leave the search");
}

#[test]
fn enter_or_esc_leaves_the_search_with_the_filter_kept_and_esc_again_clears_it() {
    for leave in [KeyCode::Enter, KeyCode::Esc] {
        let mut a = app();
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "deploy");
        a.on_key(press(leave));
        assert_eq!(a.ls.mode, Mode::List);
        assert_eq!(a.ls.query, "deploy", "{leave:?} dropped the filter");
        assert_eq!(a.ls.matches.len(), 2);
        assert!(!a.on_key(press(KeyCode::Esc)), "the first esc clears");
        assert_eq!(a.ls.query, "");
        assert_eq!(a.ls.matches.len(), 4);
        assert!(a.on_key(press(KeyCode::Esc)), "the next leaves");
    }
}

/// The same failure `pick` shipped once: a re-filter under a cursor index
/// leaves the index on whatever doc now sits there.
///
/// The doc under the cursor must land somewhere other than the top of the
/// new ranking, or a cursor that simply resets to 0 passes too. The first
/// fixture had that flaw: once a whole-word hit earned a bonus, the doc
/// under the cursor also ranked first, and the guard went silent.
#[test]
fn the_cursor_keeps_its_doc_through_a_refilter() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('G')));
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.selected().unwrap().id, "c");
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "s");
    assert_ne!(
        a.ls.matches[0], 2,
        "the fixture no longer moves the doc off the top"
    );
    assert_eq!(
        a.selected().unwrap().id,
        "c",
        "the cursor jumped to another doc"
    );
}

/// A doc named by the query outranks one that merely mentions it: the
/// title's weight is what `pick` gives the thing with a name.
#[test]
fn a_title_hit_outranks_a_preview_hit() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "deploy");
    let ids: Vec<&str> =
        a.ls.matches
            .iter()
            .map(|&i| a.docs[i].id.as_str())
            .collect();
    assert_eq!(ids, ["a", "c"], "the title hit must come first");
}

#[test]
fn enter_opens_the_doc_under_the_cursor_and_esc_returns_to_it() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.ls.mode, Mode::Detail);
    assert_eq!(a.selected().unwrap().id, "b");
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(a.ls.mode, Mode::List, "q in the detail goes back, not out");
    assert_eq!(a.selected().unwrap().id, "b");
}

#[test]
fn the_body_under_the_cursor_is_asked_for_once() {
    let mut a = app();
    assert_eq!(a.wanted(), Some("a"));
    a.set_body("a", "Run the smoke tests first.");
    assert_eq!(a.wanted(), None);
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(a.wanted(), Some("b"));
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.wanted(), None, "a body already read is not read again");
}

/// Every key each table advertises changes something, so the bar cannot
/// promise a key the screen ignores. The docs-drift idiom again, applied
/// to a key table.
#[test]
fn every_key_in_the_tables_does_something() {
    let long: String = (0..80).map(|n| format!("paragraph {n}\n\n")).collect();
    let setup = |mode: Mode| {
        let mut a = app();
        a.set_body("b", &long);
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('k')));
        match mode {
            Mode::List => {}
            Mode::Search => {
                a.on_key(press(KeyCode::Char('/')));
                typed(&mut a, "e");
            }
            Mode::Detail => {
                a.on_key(press(KeyCode::Enter));
                a.observe(80, 20);
                for _ in 0..10 {
                    a.on_key(press(KeyCode::Char('j')));
                }
            }
        }
        a
    };
    let state = |a: &App| {
        (
            a.ls.mode,
            a.ls.cursor,
            a.ls.query.clone(),
            a.ls.scroll,
            a.help.is_open(),
        )
    };
    for (mode, table) in [
        (Mode::List, LIST_KEYS),
        (Mode::Search, SEARCH_KEYS),
        (Mode::Detail, DETAIL_KEYS),
    ] {
        let name = format!("{mode:?}");
        tui::testing::assert_table_agrees(
            &name,
            table,
            if mode == Mode::Search {
                tui::testing::Input::Text
            } else {
                tui::testing::Input::Keys
            },
            &|ev| {
                let mut a = setup(mode);
                let before = state(&a);
                let quit = a.on_key(ev);
                quit || state(&a) != before
            },
        );
    }
}

#[test]
fn the_key_bar_is_the_bottom_row_in_every_mode() {
    let mut a = app();
    let last = |a: &App| row(&draw(a, 120, 30), 29);
    assert!(last(&a).contains("quit"), "{}", last(&a));
    a.on_key(press(KeyCode::Char('/')));
    assert!(last(&a).contains("done"), "{}", last(&a));
    assert!(
        !last(&a).contains("quit"),
        "the search bar advertised the list's q"
    );
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    assert!(last(&a).contains("back"), "{}", last(&a));
}

#[test]
fn the_preview_shows_the_body_under_the_cursor_and_follows_it() {
    let mut a = app();
    a.set_body("a", "Run the smoke tests first.");
    a.set_body("b", "Write them for users.");
    assert!(all(&draw(&a, 120, 30)).contains("Run the smoke tests"));
    a.on_key(press(KeyCode::Char('j')));
    let screen = all(&draw(&a, 120, 30));
    assert!(screen.contains("Write them for users"), "{screen}");
    assert!(!screen.contains("Run the smoke tests"), "{screen}");
}

/// Under the pane's width the list keeps the terminal, and the selected
/// doc says its project under its title.
#[test]
fn a_narrow_terminal_has_no_pane() {
    let mut a = app();
    a.set_body("a", "Run the smoke tests first.");
    a.observe(80, 24);
    let screen = all(&draw(&a, 80, 24));
    assert!(
        !screen.contains('│'),
        "a preview rule at 80 columns:\n{screen}"
    );
    assert!(screen.contains("Run the smoke tests"), "{screen}");
    assert_eq!(screen.matches("infra").count(), 1, "{screen}");
}

/// Letters scattered through a body are not a match. Subsequence matching
/// is right for a title, where `wac` should find "Write API conformance",
/// and wrong for 160 characters of prose, where almost any three letters
/// appear in order somewhere: rendered on a real store, `tui` matched 88
/// of 90 docs and put unrelated slugs first.
#[test]
fn letters_scattered_through_a_body_are_not_a_match() {
    let mut a = App::new(
        vec![
            doc("x", "Quarterly numbers", None, "the quick uncle is right"),
            doc("y", "Oncall", None, "tui screens, mostly"),
            doc("z", "tasqx-tui-restyle", None, "nothing here"),
        ],
        true,
    );
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "tui");
    let ids: Vec<&str> =
        a.ls.matches
            .iter()
            .map(|&i| a.docs[i].id.as_str())
            .collect();
    assert_eq!(
        ids,
        ["z", "y"],
        "a scattered body hit matched, or outranked a title"
    );
}

/// The query as a word beats the query as scattered letters. Rendered on a
/// real store, `tui` put "feedback-punctuation-variety" (t…u…i inside
/// "punctuation") above the doc filed under `tasqx-tui-restyle`, where
/// the three letters are the word the reader typed.
#[test]
fn a_query_found_whole_outranks_its_letters_scattered() {
    let mut a = App::new(
        vec![
            doc(
                "x",
                "feedback-punctuation-variety",
                None,
                "Vary the punctuation.",
            ),
            doc(
                "y",
                "House style",
                Some("tasqx-tui-restyle"),
                "Rules for screens.",
            ),
        ],
        true,
    );
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "tui");
    let ids: Vec<&str> =
        a.ls.matches
            .iter()
            .map(|&i| a.docs[i].id.as_str())
            .collect();
    assert_eq!(
        ids.first(),
        Some(&"y"),
        "scattered letters outranked the word: {ids:?}"
    );
}

/// The query sits on the header line, so the list starts one blank row
/// under it whether or not a search is open. With its own line the list
/// sat under three blank rows whenever there was no search.
#[test]
fn the_list_starts_under_the_header_and_the_query_sits_on_it() {
    let mut a = app();
    let buf = draw(&a, 120, 30);
    assert!(row(&buf, 3).contains("Deploy checklist"), "{}", all(&buf));
    a.on_key(press(KeyCode::Char('/')));
    typed(&mut a, "dep");
    let buf = draw(&a, 120, 30);
    assert!(row(&buf, 0).contains("/ dep"), "{}", row(&buf, 0));
    assert!(row(&buf, 3).contains("Deploy checklist"), "{}", all(&buf));
}

/// A body is text an agent wrote, and D19's rule holds on this screen as
/// on every other: it is sanitised on the way in.
///
/// Asserted on the stored body, not on the frame. The first version
/// checked the drawn buffer for ESC and stayed green with the sanitiser
/// removed: ratatui's buffer drops control characters itself, so the frame
/// could not tell the two apart. The guard has to read what this code
/// keeps.
#[test]
fn a_body_is_sanitised_on_the_way_in() {
    let mut a = app();
    a.set_body("a", "before\x1b]0;owned\x07after\x1b[2J");
    let kept = &a.bodies["a"];
    assert!(!kept.contains('\x1b') && !kept.contains('\x07'), "{kept:?}");
    assert!(
        kept.contains("before") && kept.contains("after"),
        "{kept:?}"
    );
}

/// D301: under slate the list sits on the canvas, the cursor row on the
/// mint band, and the key bar on its strip.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
    let a = app();
    assert_slate(|th, caps, f| render(&a, th, caps, f));
}

/// Heading levels look different from each other without any colour.
#[test]
fn heading_levels_differ_without_colour() {
    let mut a = app();
    a.set_body("a", "# One\n\n## Two\n\n### Three\n\n#### Four\n\nplain");
    a.on_key(press(KeyCode::Enter));
    a.observe(80, 24);
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let caps = crate::theme::Caps {
        depth: crate::theme::ColorDepth::None,
        ansi: true,
        unicode: true,
    };
    let th = crate::theme::load("mono", None);
    term.draw(|f| render(&a, &th, &caps, f)).unwrap();
    let buf = term.backend().buffer().clone();
    let looks: Vec<Modifier> = ["One", "Two", "Three", "Four", "plain"]
        .iter()
        .map(|w| {
            let y = (0..24).find(|&y| row(&buf, y).trim() == *w);
            buf[(1, y.unwrap_or_else(|| panic!("no {w}:\n{}", all(&buf))))].modifier
        })
        .collect();
    for (i, x) in looks.iter().enumerate() {
        assert!(!looks[..i].contains(x), "two levels look alike: {looks:?}");
    }
}

/// A doc that fits has nothing to scroll, so its strip names no scroll key.
#[test]
fn a_doc_that_fits_offers_no_scroll_keys() {
    let mut a = app();
    a.set_body("a", "Short.");
    a.on_key(press(KeyCode::Enter));
    a.observe(80, 24);
    let bar = row(&draw(&a, 80, 24), 23);
    assert!(bar.contains("esc back") && !bar.contains("j/k"), "{bar}");
    a.observe(80, 12);
    a.set_body("a", &"Long.\n\n".repeat(30));
    a.observe(80, 12);
    assert!(row(&draw(&a, 80, 12), 11).contains("j/k scroll"));
}

/// The preview is the first paragraph, not the steps after it, and a body
/// that opens with its own title does not say it twice.
#[test]
fn the_preview_is_the_first_paragraph_and_never_the_title_again() {
    let body = "# Deploy checklist\n\nRun this first.\n\n1. Tag it.\n";
    assert_eq!(lead_of(body), "Run this first.");
    assert_eq!(lead_of("# Only a heading\n"), "Only a heading");
    let mut a = app();
    a.set_body("a", body);
    for enter in [false, true] {
        if enter {
            a.on_key(press(KeyCode::Enter));
        }
        a.observe(120, 24);
        let screen = all(&draw(&a, 120, 24));
        assert_eq!(screen.matches("Deploy checklist").count(), 1, "{screen}");
    }
}

const LONG: &str = "# Deploy checklist\n\nRun the smoke tests first, and only then tell the harbor office that the winter timetable is on its way to every display.\n\n1. one\n";

/// Task #76: only the selected doc is previewed, and neither its source
/// nor its ID is in the list at any size.
#[test]
fn only_the_selected_doc_is_previewed_and_the_list_names_no_source() {
    for (w, h) in [(56, 16), (80, 24), (120, 36)] {
        let mut a = app();
        a.set_body("a", LONG);
        a.observe(w, h);
        let screen = all(&draw(&a, w, h));
        assert!(screen.contains("Run the smoke tests first"), "{screen}");
        assert!(!screen.contains("Write them for users"), "{screen}");
        assert!(!screen.contains("docs/notes.md"), "{screen}");
        assert!(
            screen.contains("4 docs") && screen.contains("2d ago"),
            "{screen}"
        );
    }
    // Under the preview pane's width the preview opens under the title.
    let mut a = app();
    a.set_body("a", LONG);
    a.observe(56, 16);
    let buf = draw(&a, 56, 16);
    let y = (0..16).find(|&y| row(&buf, y).contains("▸ Deploy checklist"));
    assert!(
        row(&buf, y.unwrap() + 1).contains("Run the smoke"),
        "{}",
        all(&buf)
    );
}

/// The selected title is read whole, on the band, where its neighbours
/// are cut to a line.
#[test]
fn the_selected_title_wraps() {
    let long = "Owner ruling: the offline timetable keeps the last update time on screen";
    let mut a = App::new(
        vec![doc("a", long, None, "x"), doc("b", long, None, "y")],
        true,
    );
    a.observe(56, 16);
    let screen = all(&draw(&a, 56, 16));
    assert_eq!(screen.matches("on screen").count(), 1, "{screen}");
    assert_eq!(screen.matches('…').count(), 1, "{screen}");
}

/// Source, whole ID and creation date come after the body, not before it.
#[test]
fn the_facts_about_a_doc_follow_its_body() {
    let id = "db5b5fab-8f4d-4e27-9da1-494c73cf256d";
    let source = "docs/operations/releases/ferry-release-checklist-winter-season-2026-2027.md";
    for (w, h) in [(40, 12), (56, 16), (80, 24), (120, 36)] {
        let mut d = doc(id, "Ferry release checklist", Some("harbor"), "x");
        d.source = source.to_string();
        let mut a = App::new(vec![d], true);
        let steps: String = (1..=60).map(|n| format!("{n}. step {n}\n")).collect();
        a.set_body(id, &format!("# Ferry release checklist\n\n{steps}"));
        a.observe(w, h);
        a.on_key(press(KeyCode::Enter));
        a.observe(w, h);
        let top = all(&draw(&a, w, h));
        assert!(top.contains("1. step 1"), "{top}");
        assert!(
            !top.contains("db5b5fab") && !top.contains("operations"),
            "{top}"
        );
        assert_eq!(top.matches("Ferry release checklist").count(), 1, "{top}");
        // Every step is on some page on the way down.
        let mut seen = top.clone();
        for _ in 0..80 {
            a.on_key(press(KeyCode::Char(' ')));
            a.observe(w, h);
            seen.push_str(&all(&draw(&a, w, h)));
        }
        for n in 1..=60 {
            assert!(
                seen.contains(&format!("{n}. step {n} ")),
                "{w}x{h}: step {n}"
            );
        }
        let end = draw(&a, w, h);
        let joined: String = (0..h).map(|y| row(&end, y).trim().to_string()).collect();
        assert!(joined.contains(id), "{}", all(&end));
        assert!(joined.contains(source), "{}", all(&end));
        assert!(joined.contains("9 Sep"), "{}", all(&end));
    }
}

/// A list of one project says which: the rows do not.
#[test]
fn a_scoped_list_names_its_project() {
    for (w, h) in [(56, 16), (120, 36)] {
        let mut a = app().scoped(Some("infra"));
        a.observe(w, h);
        let head = row(&draw(&a, w, h), 0);
        assert!(head.contains("4 docs · project infra"), "{head}");
    }
}

/// Esc comes back to the same rows under the same search.
#[test]
fn esc_restores_the_filtered_list() {
    for (w, h) in [(56, 16), (120, 36)] {
        let mut a = app();
        a.observe(w, h);
        a.on_key(press(KeyCode::Char('/')));
        typed(&mut a, "infra");
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Char('j')));
        let id = a.selected().unwrap().id.clone();
        a.set_body(&id, LONG);
        let before = all(&draw(&a, w, h));
        a.on_key(press(KeyCode::Enter));
        a.observe(w, h);
        a.on_key(press(KeyCode::Char('G')));
        a.on_key(press(KeyCode::Esc));
        assert_eq!(all(&draw(&a, w, h)), before);
    }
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
    assert!(a.on_key(ctrl('c')), "ctrl-c did not leave");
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
        for want in ["Nothing matches \"zzqx\".", "ctrl-w", "show all 4 docs"] {
            assert!(text.contains(want), "{w}: no {want}\n{text}");
        }
        a.on_key(press(KeyCode::Enter));
        let text = all(&draw(&a, w, h));
        assert!(text.contains("applied \u{b7} 0 of 4"), "{text}");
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
