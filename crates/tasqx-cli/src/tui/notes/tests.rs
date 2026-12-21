//! The notes browser as a reader uses it: its filters, its keys, its list and
//! its reader. The fixtures here serve the tests beside the other parts too.

use super::keys::{DETAIL_KEYS, LIST_KEYS};
use super::removal::CONFIRM_KEYS;
use super::*;
use crate::tui::browser::testing::{all, altgr, assert_slate, ctrl, press, row};
use crate::tui::browser::SEARCH_KEYS;
use ratatui::buffer::Buffer;
use serde_json::json;

pub(super) fn note(short: i64, body: &str, status: &str, promoted: Option<&str>) -> Note {
    Note::new(
        &json!({
            "id": format!("uuid-{short}"),
            "short_id": short,
            "_rev": short * 10,
            "body": body,
            "project": if short % 2 == 0 { Value::Null } else { json!("api") },
            "status": status,
            "has_links": body.contains("https://"),
            "promoted_to": promoted,
            "promoted_task_short_id": promoted.map(|_| 64),
        }),
        "2d ago".to_string(),
    )
}

fn notes() -> Vec<Note> {
    vec![
        note(4, "idea: a dark-mode toggle", "open", None),
        note(
            3,
            "read https://www.rfc-editor.org/rfc/rfc9457 first",
            "open",
            None,
        ),
        note(2, "try the tracing exporter", "open", None),
        note(1, "filed already", "archived", Some("task:abc")),
    ]
}

fn app_with(filter: Filter) -> App {
    let mut a = App::new(notes(), filter, true);
    a.observe(100, 24);
    a
}

pub(super) fn app() -> App {
    app_with(Filter::default())
}

pub(super) fn ch(c: char) -> KeyEvent {
    press(KeyCode::Char(c))
}

fn ids(a: &App) -> Vec<i64> {
    a.ls.matches.iter().map(|&i| a.notes[i].short_id).collect()
}

pub(super) fn draw(a: &App, w: u16, h: u16) -> Buffer {
    crate::tui::list::draw(w, h, |th, caps, f| render(a, th, caps, f))
}

/// Under `tui::FLOOR` the screen draws the "window too small" lines and
/// nothing else (owner ruling 2026-12-20).
#[test]
fn under_the_floor_the_screen_says_the_window_is_too_small() {
    let mut a = app();
    a.observe(30, 20);
    let text = all(&draw(&a, 30, 20));
    assert!(
        text.contains("window too small") && text.contains("30x20 · needs 40x12"),
        "{text}"
    );
    assert!(!all(&draw(&a, 40, 12)).contains("too small"));
}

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

/// Every write carries the rev the screen read.
#[test]
fn the_writes_carry_the_rev_they_read() {
    let mut a = app();
    a.on_key(ch('j'));
    assert_eq!(
        a.on_key(ch('a')),
        Outcome::Do(Op::Status {
            id: "uuid-3".into(),
            short_id: 3,
            rev: 30,
            to: "archived"
        })
    );
    assert_eq!(
        a.on_key(ch('t')),
        Outcome::Do(Op::Promote {
            id: "uuid-3".into(),
            short_id: 3,
            rev: 30,
            to: "task"
        })
    );
    assert_eq!(
        a.on_key(ch('m')),
        Outcome::Do(Op::Promote {
            id: "uuid-3".into(),
            short_id: 3,
            rev: 30,
            to: "memory"
        })
    );
}

/// `a` on an archived note brings it back.
#[test]
fn a_on_an_archived_note_unarchives_it() {
    let mut a = App::new(
        vec![note(5, "set aside", "archived", None)],
        Filter {
            show: Show::Archived,
            ..Filter::default()
        },
        true,
    );
    assert!(matches!(
        a.on_key(ch('a')),
        Outcome::Do(Op::Status { to: "open", .. })
    ));
}

/// The bar says what `a` will do to the note under the cursor.
#[test]
fn the_a_label_follows_the_note_under_the_cursor() {
    let mut a = App::new(
        vec![
            note(6, "still open", "open", None),
            note(5, "set aside", "archived", None),
        ],
        Filter {
            show: Show::All,
            ..Filter::default()
        },
        true,
    );
    a.observe(140, 24);
    let bar = row(&draw(&a, 140, 24), 23);
    assert!(
        bar.contains("a archive") && !bar.contains("unarchive"),
        "{bar}"
    );
    a.on_key(ch('j'));
    let bar = row(&draw(&a, 140, 24), 23);
    assert!(bar.contains("a unarchive"), "{bar}");
}

/// A note key acts only when pressed plain. Ctrl-a is GNU screen's
/// prefix and tmux sends Esc+key as Alt, so a chord that archived,
/// promoted or removed a note would write on a keystroke meant for
/// something else.
#[test]
fn a_chord_on_a_note_key_never_writes() {
    let chord = |c: char, m: KeyModifiers| KeyEvent::new(KeyCode::Char(c), m);
    for detail in [false, true] {
        for key in [
            chord('a', KeyModifiers::CONTROL),
            chord('t', KeyModifiers::ALT),
            chord('m', KeyModifiers::ALT),
            chord('x', KeyModifiers::CONTROL),
            chord('l', KeyModifiers::ALT),
        ] {
            let mut a = app();
            if detail {
                a.on_key(press(KeyCode::Enter));
            }
            let before = (a.confirm.clone(), a.filter.links);
            assert_eq!(a.on_key(key), Outcome::Stay, "{key:?} acted");
            assert_eq!((a.confirm.clone(), a.filter.links), before, "{key:?} acted");
        }
    }
    let mut a = app();
    a.on_key(ch('x'));
    assert_eq!(
        a.on_key(chord('y', KeyModifiers::CONTROL)),
        Outcome::Stay,
        "ctrl-y removed the note"
    );
}

/// A promoted note is offered no promote key, and a promote key pressed
/// anyway is answered on the screen, not sent.
#[test]
fn a_promoted_note_offers_no_promote_keys() {
    let mut a = app_with(Filter {
        show: Show::Archived,
        ..Filter::default()
    });
    let bar = row(&draw(&a, 140, 24), 23);
    assert!(!bar.contains("task") && !bar.contains("memory"), "{bar}");
    assert_eq!(a.on_key(ch('t')), Outcome::Stay);
    let screen = all(&draw(&a, 140, 24));
    assert!(
        screen.contains("Note #1 was already promoted to task #64"),
        "{screen}"
    );
    let open = app();
    let bar = row(&draw(&open, 140, 24), 23);
    assert!(bar.contains("task") && bar.contains("memory"), "{bar}");
}

/// The engine refuses to unarchive a promoted note, so the bar does not
/// offer `a` on one, and `a` pressed anyway is answered on screen.
#[test]
fn a_promoted_note_offers_no_archive_key() {
    let mut a = app_with(Filter {
        show: Show::Archived,
        ..Filter::default()
    });
    let bar = row(&draw(&a, 140, 24), 23);
    assert!(!bar.contains("archive"), "{bar}");
    assert_eq!(a.on_key(ch('a')), Outcome::Stay, "a promoted note was sent");
    let screen = all(&draw(&a, 140, 24));
    assert!(screen.contains("Note #1 was already promoted"), "{screen}");
}

/// A refusal from the API is a line on the screen, never the end of it.
#[test]
fn a_refusal_is_shown_inline() {
    let mut a = app();
    a.said(Err("note #4 changed since it was read".into()));
    let screen = all(&draw(&a, 100, 24));
    assert!(
        row(&draw(&a, 100, 24), 22).contains("changed since it was read"),
        "{screen}"
    );
    a.on_key(ch('j'));
    assert!(!all(&draw(&a, 100, 24)).contains("changed since"));
}

/// After a write the list is read again: an archived note leaves the open
/// view and the cursor takes the row that replaced it.
#[test]
fn a_reload_keeps_the_cursor_in_place() {
    let mut a = app();
    a.on_key(ch('j'));
    let mut fresh = notes();
    fresh[1] = note(3, "read https://example.com", "archived", None);
    a.reload(fresh);
    assert_eq!(ids(&a), [4, 2]);
    assert_eq!(a.selected().unwrap().short_id, 2);
    a.on_key(press(KeyCode::Enter));
    a.reload(vec![note(9, "new", "open", None)]);
    assert_eq!(a.ls.mode, Mode::List, "the detail outlived its note");
}

/// The detail view shows the body whole: a URL longer than the line is
/// broken across lines, never cut with an ellipsis.
#[test]
fn the_detail_shows_a_long_url_whole() {
    let url = format!("https://example.com/{}", "a".repeat(150));
    let mut a = App::new(
        vec![note(5, &format!("see {url} soon"), "open", None)],
        Filter::default(),
        true,
    );
    a.observe(60, 24);
    a.on_key(press(KeyCode::Enter));
    let buf = draw(&a, 60, 24);
    let joined: String = (3..10).map(|y| row(&buf, y).trim().to_string()).collect();
    assert!(joined.contains(&url), "{}", all(&buf));
    // Its row is one line; the text under it is the note.
    assert!(!row(&buf, 3).contains(&url));
    assert!(
        (4..23).all(|y| !row(&buf, y).contains('…')),
        "{}",
        all(&buf)
    );
}

/// Clusters are kept whole and measured as the frame draws them: a space
/// that carries an accent is a character, a joined emoji is not cut in
/// two, and Arabic pairs do not push the end of a word off the screen.
#[test]
fn wrap_body_measures_clusters_as_the_frame_draws_them() {
    let accent = format!("{} \u{301}CAFE", "x".repeat(8));
    assert_eq!(wrap_body(&accent, 8), ["xxxxxxxx", " \u{301}CAFE"]);
    let coder = "\u{1f469}\u{200d}\u{1f4bb}";
    assert_eq!(
        wrap_body(&coder.repeat(3), 5),
        [coder.repeat(2), coder.into()]
    );
    let arabic = format!("{}SUFFIX", "\u{644}\u{627}".repeat(34));
    for w in [12, 47] {
        let lines = wrap_body(&arabic, w);
        assert_eq!(lines.concat(), arabic);
        assert!(lines.iter().all(|l| task_row::cells(l) <= w), "{lines:?}");
    }
    let a = App::new(
        vec![note(4, &arabic, "open", None)],
        Filter::default(),
        true,
    );
    let (_, text) = at(a, 56, 16, &[KeyCode::Enter]);
    assert!(text.contains("SUFFIX"), "{text}");
    assert!(text.contains("2d ago"), "the edge was pushed off:\n{text}");
}

/// The open note keeps its own first line in its row, says its state with
/// the other facts, and does not say that line twice.
#[test]
fn an_open_note_keeps_its_first_line_in_its_row() {
    let (_, text) = at(inbox(), 80, 24, &[J, J, J, KeyCode::Enter]);
    let y = y_of(&text, "\u{25b8} #11");
    let line = |n: usize| text.lines().nth(n).unwrap();
    assert!(line(y).contains("Packing list"), "{text}");
    assert!(line(y + 1).contains("open  \u{b7}  api"), "{text}");
    assert!(line(y + 2).contains("- charger"), "{text}");
    assert_eq!(text.matches("Packing list").count(), 1, "{text}");
    // A first line its row cannot show whole is read under it.
    let (_, text) = at(inbox(), 80, 24, &[J, J, J, J, KeyCode::Enter]);
    assert!(text.matches("The East Pier").count() > 4, "{text}");
}

/// The strip names no movement where there is nowhere to move, and both
/// keys that keep a note.
#[test]
fn the_strip_names_only_keys_that_do_something() {
    let one = || {
        App::new(
            vec![note(4, "short", "open", None)],
            Filter::default(),
            true,
        )
    };
    for keys in [&[][..], &[KeyCode::Enter]] {
        let (_, text) = at(one(), 160, 24, keys);
        let bar = text.lines().last().unwrap();
        assert!(!bar.contains("j/k") && !bar.contains("ends"), "{bar}");
        assert!(!bar.contains("page"), "{bar}");
    }
    let (_, text) = at(inbox(), 160, 24, &[]);
    assert!(text.lines().last().unwrap().contains("j/k move"), "{text}");
    let (_, text) = at(inbox(), 40, 12, &[X]);
    let bar = text.lines().last().unwrap();
    assert!(bar.contains("y remove permanently   n/esc keep"), "{bar}");
}

/// A search inside one project still says which project.
#[test]
fn the_project_stays_in_the_header_while_searching() {
    let filter = Filter {
        project: Some("api".into()),
        query: "note".into(),
        ..Filter::default()
    };
    let v = vec![note(3, "note 3", "open", None)];
    let (_, text) = at(App::new(v, filter, true), 80, 24, &[]);
    assert!(
        text.lines().next().unwrap().contains("project api"),
        "{text}"
    );
}

/// Every key each table advertises changes something or asks for a
/// write, so the bar cannot promise a key the screen ignores (D121(c)).
#[test]
fn every_key_in_the_tables_does_something() {
    let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let setup = |table: &str| {
        let mut v = notes();
        v[1] = note(3, &long, "open", None);
        let mut a = App::new(v, Filter::default(), true);
        a.observe(80, 20);
        a.on_key(ch('j'));
        match table {
            "search" => {
                a.on_key(ch('/'));
                a.on_key(ch('e'));
            }
            "detail" => {
                a.on_key(press(KeyCode::Enter));
                for _ in 0..10 {
                    a.on_key(ch('j'));
                }
            }
            "confirm" => {
                a.on_key(ch('x'));
                a.question_seen();
            }
            _ => {}
        }
        a
    };
    let state = |a: &App| {
        (
            a.ls.mode,
            a.ls.cursor,
            a.ls.query.clone(),
            a.ls.scroll,
            a.filter.links,
            a.confirm.clone(),
            a.kept.clone(),
            a.echo.clone(),
            a.help.is_open(),
        )
    };
    for (name, table) in [
        ("list", LIST_KEYS),
        ("search", SEARCH_KEYS),
        ("detail", DETAIL_KEYS),
        ("confirm", CONFIRM_KEYS),
    ] {
        // Confirming answers every key (any but y keeps the note); the
        // search types the printable ones, and only those.
        let input = match name {
            "search" => tui::testing::Input::Text,
            "confirm" => tui::testing::Input::Any,
            _ => tui::testing::Input::Keys,
        };
        tui::testing::assert_table_agrees(name, table, input, &|ev| {
            let mut a = setup(name);
            let before = state(&a);
            let out = a.on_key(ev);
            out != Outcome::Stay || state(&a) != before
        });
    }
}

#[test]
fn the_list_names_the_question_and_draws_the_rows() {
    let a = app();
    let buf = draw(&a, 100, 24);
    assert!(row(&buf, 0).contains("3 open notes"), "{}", row(&buf, 0));
    assert!(row(&buf, 3).contains("▸ #4"), "{}", all(&buf));
    assert!(row(&buf, 5).contains('↗'), "{}", all(&buf));
    assert!(row(&buf, 23).contains("quit"), "{}", row(&buf, 23));
}

/// A body is sanitised on the way in (D19), asserted on what the screen
/// keeps, since ratatui's buffer drops control characters by itself.
#[test]
fn a_body_is_sanitised_on_the_way_in() {
    let n = note(7, "before\x1b]0;owned\x07after", "open", None);
    assert!(!n.body.contains('\x1b') && !n.body.contains('\x07'));
    assert!(n.body.contains("before") && n.body.contains("after"));
}

/// D301: under slate the list sits on the canvas, the cursor row on the
/// mint band, and the key bar on its strip.
#[test]
fn under_slate_the_cursor_row_is_the_band_and_the_keys_a_strip() {
    let a = app();
    assert_slate(|th, caps, f| render(&a, th, caps, f));
}

/// The packing list the study's reader is checked with: indentation, runs
/// of spaces, a blank line and a link longer than any line.
pub(super) const PACKING: &str = "Packing list\n  - charger\n      Sunday    08:10   10:40\n\n\
    https://docs.example.org/harbor/field-tests/2026-12/airplane-mode-protocol?section=before\
    -departure&revision=14#checklist\nAsk Noor.";

/// Fourteen open notes, #14 first; #11 is the packing list and #10 has a
/// first line no width here shows whole.
pub(super) fn inbox() -> App {
    let v = (1..=14)
        .rev()
        .map(|n| match n {
            11 => note(11, PACKING, "open", None),
            10 => note(
                10,
                &"The East Pier display is wrong ".repeat(8),
                "open",
                None,
            ),
            _ => note(n, &format!("short note {n}"), "open", None),
        })
        .collect();
    App::new(v, Filter::default(), true)
}

pub(super) fn at(mut a: App, w: u16, h: u16, keys: &[KeyCode]) -> (App, String) {
    a.observe(w, h);
    for k in keys {
        a.on_key(press(*k));
        a.observe(w, h);
    }
    let text = all(&draw(&a, w, h));
    (a, text)
}

/// The screen row that shows `what`.
pub(super) fn y_of(text: &str, what: &str) -> usize {
    text.lines()
        .position(|l| l.contains(what))
        .unwrap_or_else(|| panic!("no {what:?} in\n{text}"))
}

pub(super) const J: KeyCode = KeyCode::Char('j');
pub(super) const X: KeyCode = KeyCode::Char('x');
pub(super) const N: KeyCode = KeyCode::Char('n');

/// Task #74: the note under the cursor shows more of itself, its
/// neighbours keep one line each, and its ID and the count stay.
#[test]
fn only_the_selected_note_is_previewed() {
    for (w, h) in [(56, 16), (80, 24), (120, 36)] {
        let (_, text) = at(inbox(), w, h, &[J, J, J]);
        assert!(text.contains("14 open notes"), "{text}");
        let y = y_of(&text, "\u{25b8} #11");
        assert!(
            text.lines().nth(y).unwrap().contains("Packing list"),
            "{text}"
        );
        assert!(
            text.lines().nth(y + 1).unwrap().contains("- charger"),
            "{text}"
        );
        assert_eq!(y_of(&text, "#12"), y - 1, "{text}");
        let long = text.lines().filter(|l| l.contains("East Pier")).count();
        assert_eq!(long, 1, "a neighbour took a second line:\n{text}");
        assert!(
            text.contains("6 lines") && text.contains("holds a link"),
            "{text}"
        );
    }
}

/// A selected note at the end of a list longer than the screen shows all
/// of its preview, and the row over the keys says which notes are shown.
#[test]
fn the_last_note_shows_its_whole_preview_and_the_range() {
    let (_, text) = at(inbox(), 56, 16, &[KeyCode::Char('G')]);
    let y = y_of(&text, "\u{25b8} #1 ");
    assert!(text.lines().nth(y + 1).unwrap().contains("api"), "{text}");
    assert!(text.lines().nth(14).unwrap().contains("of 14"), "{text}");
}

/// Enter opens the note where it stands: the ID line keeps its row and
/// the count its place, and the body under it is the note's own text.
#[test]
fn enter_reads_the_note_in_its_place_and_esc_puts_the_list_back() {
    for (w, h) in [(80, 24), (120, 36)] {
        let mut a = inbox();
        for c in ['/', 'a'] {
            a.on_key(ch(c));
        }
        a.on_key(press(KeyCode::Enter));
        let (a, before) = at(a, w, h, &[J, J, J]);
        let (a, text) = at(a, w, h, &[KeyCode::Enter]);
        assert!(text.contains("filter applied \u{b7} 2 of 14"), "{text}");
        let (_, after) = at(a, w, h, &[KeyCode::Esc]);
        assert_eq!(before, after);
    }
    let (_, list) = at(inbox(), 80, 24, &[J, J, J]);
    let (_, text) = at(inbox(), 80, 24, &[J, J, J, KeyCode::Enter]);
    assert_eq!(y_of(&list, "\u{25b8} #11"), y_of(&text, "\u{25b8} #11"));
    let col = |s: &str| {
        let l = text.lines().nth(y_of(&text, s)).unwrap();
        l[..l.find(s).unwrap()].chars().count()
    };
    assert_eq!(col("- charger"), col("Packing list") + 2, "{text}");
    assert!(text.contains("    Sunday    08:10   10:40"), "{text}");
    let y = y_of(&text, "\u{25b8} #11");
    let head = text.lines().nth(y).unwrap();
    assert!(
        head.contains("Packing list") && head.contains("2d ago"),
        "{text}"
    );
}

/// The whole note can be read at the smallest reviewed size.
#[test]
fn a_long_note_scrolls_to_its_last_line_at_56_columns() {
    let (_, top) = at(inbox(), 56, 16, &[J, J, J, KeyCode::Enter]);
    let (_, end) = at(
        inbox(),
        56,
        16,
        &[J, J, J, KeyCode::Enter, KeyCode::Char('G')],
    );
    assert!(top.contains("Packing list"), "{top}");
    assert!(end.contains("Ask Noor."), "{end}");
    assert!(end.contains("#11"), "the ID scrolled away:\n{end}");
}

/// An archived note says so in a word, not only by a quieter colour.
#[test]
fn an_archived_note_says_so_on_its_row() {
    let a = app_with(Filter {
        show: Show::All,
        ..Filter::default()
    });
    let (_, text) = at(a, 80, 24, &[]);
    let row = text.lines().nth(y_of(&text, "#1 ")).unwrap();
    assert!(row.contains("promoted"), "{text}");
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
