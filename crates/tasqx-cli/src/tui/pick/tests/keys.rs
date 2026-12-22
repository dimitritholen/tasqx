//! The key tables, the bar and the help they fill.

use ratatui::crossterm::event::KeyCode;
use serde_json::{json, Value};

use super::{all_text, app, draw, line_at, press, search, task, uid};
use crate::theme;
use crate::tui::list::Mode;
use crate::tui::pick::choose_keys::{CHOOSE_FILTERED_KEYS, CHOOSE_KEYS};
use crate::tui::pick::detail_keys::DETAIL_FIT_KEYS;
use crate::tui::pick::list_keys::{LIST_EMPTY_KEYS, SCOPE_EMPTY_KEYS};
use crate::tui::pick::search_keys::SEARCH_EMPTY_KEYS;
use crate::tui::pick::{App, DETAIL_KEYS, LIST_FILTERED_KEYS, LIST_KEYS, SEARCH_KEYS};
use crate::tui::{self, Key};

/// Every key each table advertises changes something, so the bar cannot
/// promise a key the screen ignores (D62's rule, D121(c)); and every key a
/// table leaves out does nothing, so the help hides no binding (D302).
#[test]
fn every_key_in_the_tables_does_something() {
    let long: Vec<Value> = (0..60)
        .map(|n| json!({ "body": format!("note {n}"), "created": "2026-09-01T00:00:00Z" }))
        .collect();
    let setup = |mode: Mode| {
        let mut a = app();
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('j')));
        a.on_key(press(KeyCode::Char('k')));
        match mode {
            Mode::List => {}
            // `a` keeps all four and ranks #43 third, so up and down
            // both have somewhere to go.
            Mode::Search => search(&mut a, "a"),
            Mode::Detail => {
                a.on_key(press(KeyCode::Enter));
                let mut t = task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[]);
                t["annotations"] = json!(long);
                a.set_detail(&uid(43), Ok(t));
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
            a.mode(),
            a.cursor(),
            a.ls.query.clone(),
            a.ls.scroll,
            a.help_open(),
            a.status.clone(),
        )
    };
    // The empty states: a search that matched nothing, kept and still open.
    let empty = |open: bool| {
        let mut a = app();
        search(&mut a, "zzqx");
        if !open {
            a.on_key(press(KeyCode::Enter));
        }
        a
    };
    // A search kept, with the cursor off the ends so j and k both move.
    let filtered = || {
        let mut a = setup(Mode::Search);
        a.on_key(press(KeyCode::Enter));
        a
    };
    let fits = || {
        let mut a = setup(Mode::List);
        a.on_key(press(KeyCode::Enter));
        a.set_detail(
            &uid(43),
            Ok(task(43, "Publish API docs", "work.tasqx", "M", 6.0, &[])),
        );
        a
    };
    type State<'a> = (&'a str, &'a [Key], &'a dyn Fn() -> App);
    let chooser = || setup(Mode::List).choosing(None);
    let chooser_filtered = || {
        let mut a = setup(Mode::Search).choosing(None);
        a.on_key(press(KeyCode::Enter));
        a
    };
    let tables: [State; 9] = [
        ("chooser", CHOOSE_KEYS, &chooser),
        (
            "chooser with a search kept",
            CHOOSE_FILTERED_KEYS,
            &chooser_filtered,
        ),
        ("list", LIST_KEYS, &|| setup(Mode::List)),
        ("list with a search kept", LIST_FILTERED_KEYS, &filtered),
        ("search", SEARCH_KEYS, &|| setup(Mode::Search)),
        ("card", DETAIL_KEYS, &|| setup(Mode::Detail)),
        ("card that fits", DETAIL_FIT_KEYS, &fits),
        ("empty list", LIST_EMPTY_KEYS, &|| empty(false)),
        ("empty search", SEARCH_EMPTY_KEYS, &|| empty(true)),
    ];
    for (mode, table, make) in tables {
        let input = if mode.starts_with("search") || mode == "empty search" {
            tui::testing::Input::Text
        } else {
            tui::testing::Input::Keys
        };
        tui::testing::assert_table_agrees(mode, table, input, &|ev| {
            let mut a = make();
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        });
    }
}

/// The bar that says what a key does must agree with what it does: the one
/// key with an effect on the store is `s` in both tables that carry it, and
/// Enter is never described as starting anything.
#[test]
fn the_key_tables_say_s_starts_and_enter_reads() {
    for table in [LIST_KEYS, DETAIL_KEYS] {
        let s = table
            .iter()
            .find(|k| k.keys == "s")
            .expect("s is in the table");
        assert!(s.help.contains("start"), "{}", s.help);
    }
    let enter = LIST_KEYS.iter().find(|k| k.keys == "enter").unwrap();
    assert!(!enter.help.contains("start"), "{}", enter.help);
}

/// The key bar is the bottom row in every mode, drawn from that mode's table.
#[test]
fn the_key_bar_is_the_bottom_row_in_every_mode() {
    let mut a = app();
    let last = |a: &App| line_at(&draw(a, 100, 24), 23);
    assert!(
        last(&a).contains("leave") && last(&a).contains("start"),
        "{}",
        last(&a)
    );
    a.on_key(press(KeyCode::Char('/')));
    assert!(
        last(&a).contains("done") && !last(&a).contains("leave"),
        "{}",
        last(&a)
    );
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(42), Ok(task(42, "Ship", "w", "H", 11.8, &[])));
    assert!(
        last(&a).contains("back") && last(&a).contains("start"),
        "{}",
        last(&a)
    );
}

/// In the search, Esc keeps the filter, so the empty result may not tell the
/// reader Esc clears it.
#[test]
fn the_empty_result_names_the_key_that_does_it_in_each_mode() {
    let mut a = app();
    search(&mut a, "zzqx");
    let text = all_text(&draw(&a, 100, 12));
    assert!(!text.contains("esc "), "{text}");
    assert!(text.contains("backspace"), "{text}");
    a.on_key(press(KeyCode::Enter));
    let text = all_text(&draw(&a, 100, 12));
    assert!(text.contains("esc   show all 4 tasks"), "{text}");
    assert!(!text.contains("backspace"), "{text}");
}

/// Every mode's bar names the way out at any width the screen draws, down to
/// the floor's 40 columns, where the list's bar used to drop `q` and `esc`
/// whole.
#[test]
fn every_bar_names_the_way_out_at_any_width() {
    for w in 40..=100u16 {
        let mut a = app();
        a.observe(w, 12);
        assert!(line_at(&draw(&a, w, 12), 11).contains("q "), "list at {w}");
        a.on_key(press(KeyCode::Char('/')));
        assert!(
            line_at(&draw(&a, w, 12), 11).contains("enter"),
            "search at {w}"
        );
        a.on_key(press(KeyCode::Enter));
        a.on_key(press(KeyCode::Enter));
        a.set_detail(&uid(42), Ok(task(42, "Ship", "w", "H", 11.8, &[])));
        assert!(line_at(&draw(&a, w, 12), 11).contains("esc"), "card at {w}");
    }
}

/// With nothing listed, the bar names only keys that still do something
/// (D62): no enter, no `s`, no moving.
#[test]
fn an_empty_list_bar_names_only_live_keys() {
    let mut a = app();
    search(&mut a, "zzqx");
    a.on_key(press(KeyCode::Enter));
    let bar = line_at(&draw(&a, 100, 12), 11);
    for dead in ["enter", "s start", "j/k", "g/G"] {
        assert!(
            !bar.contains(dead),
            "{dead:?} offered with nothing listed: {bar}"
        );
    }
    assert!(bar.contains("esc") && bar.contains("q "), "{bar}");
    // The search line's own bar, with nothing matching, drops its move keys.
    a.on_key(press(KeyCode::Char('/')));
    let bar = line_at(&draw(&a, 100, 12), 11);
    assert!(!bar.contains("move"), "{bar}");
}

/// `q` leaves `pick`: to the shell, or back to the dashboard it was opened
/// from. Its word on the bar must be true in both.
#[test]
fn q_is_called_what_it_does_from_either_door() {
    // Found by what the bar prints, since Esc shares `q`'s row when there is
    // no search to clear (`q / esc`).
    for table in [LIST_KEYS, LIST_FILTERED_KEYS, LIST_EMPTY_KEYS] {
        let q = table
            .iter()
            .filter_map(|k| k.footer.as_ref())
            .find(|h| h.keys == "q")
            .expect("every list table names q");
        assert_eq!(q.word, "leave");
    }
}

/// The §5 sample in DESIGN.md says it was captured from the binary; its key
/// bar must be the one the screen draws from its own table in that state (a
/// search kept, 88 columns), or the doc is describing a screen that is gone.
///
/// It reads §5 and stops at the next `## ` heading, rather than compiling the
/// whole spec into the test binary (task #62).
#[test]
fn the_design_sample_shows_the_bar_the_screen_draws() {
    use std::io::BufRead;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../DESIGN.md");
    let file = std::fs::File::open(path).expect("DESIGN.md at the workspace root");
    let section: String = std::io::BufReader::new(file)
        .lines()
        .map(|l| l.expect("DESIGN.md is UTF-8"))
        .skip_while(|l| !l.starts_with("## 5. "))
        .enumerate()
        .take_while(|(i, l)| *i == 0 || !l.starts_with("## "))
        .map(|(_, l)| l + "\n")
        .collect();
    let sample = section
        .split("**10 — Task browser")
        .nth(1)
        .and_then(|s| s.split("```console").nth(1))
        .and_then(|s| s.split("```").next())
        .expect("DESIGN.md §5 has the task browser sample");
    let bar = sample
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap()
        .trim_end();
    let mut a = app();
    search(&mut a, "api");
    a.on_key(press(KeyCode::Enter));
    a.observe(88, 12);
    assert_eq!(line_at(&draw(&a, 88, 12), 11), bar);
}

/// With no search kept, Esc leaves, so the bar may not call it `clear`.
#[test]
fn esc_is_not_called_clear_when_there_is_nothing_to_clear() {
    let mut a = app();
    let bar = line_at(&draw(&a, 100, 24), 23);
    assert!(!bar.contains("esc clear"), "{bar}");
    search(&mut a, "api");
    a.on_key(press(KeyCode::Enter));
    let bar = line_at(&draw(&a, 100, 24), 23);
    assert!(bar.contains("esc clear"), "{bar}");
}

/// At the narrowest width the screen draws, the bar keeps the keys that DO
/// something over the ones that only look: the way out, then `s`, then the
/// rest. It used to drop `s start` at 40 columns and keep `enter read`.
#[test]
fn a_narrow_bar_keeps_the_key_with_an_effect() {
    let mut a = app();
    a.observe(40, 12);
    let bar = line_at(&draw(&a, 40, 12), 11);
    assert!(bar.contains("s start"), "{bar}");
    assert!(bar.contains("q leave"), "{bar}");
    assert!(
        !bar.contains("enter read"),
        "a looking key outranked s: {bar}"
    );
}

/// D302: at 60 columns the bar keeps how to move and how to see every key,
/// ahead of `/ search`, which the help still names.
#[test]
fn a_sixty_column_bar_keeps_moving_ahead_of_search() {
    let mut a = app();
    a.observe(60, 20);
    let bar = line_at(&draw(&a, 60, 20), 19);
    assert!(bar.contains("j/k move"), "{bar}");
    assert!(bar.contains("? keys"), "{bar}");
    assert!(bar.contains("q leave"), "{bar}");
    let at = |h: &str| bar.find(h);
    assert!(
        at("/ search").is_none() || at("j/k move") < at("/ search"),
        "{bar}"
    );
}

/// D302: `?` opens the help over the list, the card or the chooser, and
/// closing it acts on nothing behind it: the cursor, the kept search and the
/// card are as they were, and the `s` that closed it started nothing.
#[test]
fn closing_the_help_restores_the_screen_behind_it() {
    let mut a = app();
    search(&mut a, "a");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Char('j')));
    let before = (a.mode(), a.cursor(), a.ls.query.clone());
    for close in [
        KeyCode::Char('s'),
        KeyCode::Enter,
        KeyCode::Char('q'),
        KeyCode::Esc,
    ] {
        assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
        assert!(a.help_open());
        let text = all_text(&draw(&a, 80, 24));
        assert!(
            text.contains("tasqx keys") && text.contains("IN THE LIST"),
            "{text}"
        );
        assert_eq!(
            a.on_key(press(close)),
            None,
            "{close:?} acted behind the help"
        );
        assert!(!a.help_open());
        assert_eq!(
            (a.mode(), a.cursor(), a.ls.query.clone()),
            before,
            "{close:?}"
        );
    }
    // From the card, the help comes back to the card.
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Char('?')));
    assert!(a.help_open());
    a.on_key(press(KeyCode::Char('x')));
    assert_eq!(a.mode(), Mode::Detail);
    // In the search, `?` is a letter of the query.
    let mut a = app();
    a.on_key(press(KeyCode::Char('/')));
    a.on_key(press(KeyCode::Char('?')));
    assert!(!a.help_open() && a.ls.query == "?");
}

/// The help tells the two meanings of the keys a reader carries in from the
/// dashboard apart, and in the chooser it says Enter launches.
#[test]
fn the_help_says_what_enter_and_s_do_here() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('?')));
    let text = all_text(&draw(&a, 120, 36));
    let s = LIST_KEYS.iter().find(|k| k.keys == "s").unwrap();
    assert!(
        text.contains(s.help) && text.contains("never starts it"),
        "{text}"
    );
    let mut c = app().choosing(None);
    c.on_key(press(KeyCode::Char('?')));
    let text = all_text(&draw(&c, 120, 36));
    assert!(
        text.contains("work") && text.contains("launches the agent"),
        "{text}"
    );
}

/// D301, D302: the help is a screen like the others, so under slate it sits on
/// the canvas and its strip on the key ground, scrolling or not.
#[test]
fn under_slate_the_help_sits_on_the_canvas_and_its_strip() {
    for (w, h) in [(80u16, 24u16), (120, 40)] {
        let mut a = app();
        a.theme = theme::load("slate", None);
        a.on_key(press(KeyCode::Char('?')));
        let buf = draw(&a, w, h);
        crate::tui::testing::assert_slate_ground(&buf, 0, 0..0, h - 1);
    }
}

/// The empty result shows the text as typed and every key that recovers.
#[test]
fn a_zero_match_query_is_quoted_with_the_keys_that_recover() {
    let mut a = app();
    search(&mut a, "c:\\zz");
    for w in [40, 56, 80, 120] {
        let text = all_text(&draw(&a, w, 16));
        for needle in [
            "Nothing matches \"c:\\zz\".",
            "backspace   edit the search",
            "ctrl-w      remove a word",
            "ctrl-u      show all 4 tasks",
        ] {
            assert!(text.contains(needle), "{w}: {needle:?} missing:\n{text}");
        }
    }
    a.on_key(press(KeyCode::Enter));
    let text = all_text(&draw(&a, 56, 16));
    assert!(text.contains("/     edit the search"), "{text}");
    assert!(text.contains("esc   show all 4 tasks"), "{text}");
}

/// Down to the smallest window a screen draws in (D285), an applied filter
/// shows the key that clears it, beside what acts and the way out.
#[test]
fn an_applied_filter_names_its_way_out_at_every_width() {
    for w in 40..=120 {
        for choose in [false, true] {
            for query in ["api", "zzqx"] {
                let mut a = app();
                if choose {
                    a = a.choosing(None);
                }
                a.observe(w, 12);
                search(&mut a, query);
                a.on_key(press(KeyCode::Enter));
                let bar = line_at(&draw(&a, w, 12), 11);
                let acts = match (query, choose) {
                    ("zzqx", _) => "esc clear",
                    (_, true) => "enter launch",
                    (_, false) => "s start",
                };
                for hint in ["esc clear", acts, "q leave"] {
                    assert!(bar.contains(hint), "{w} {query}: no {hint:?}: {bar}");
                }
            }
        }
    }
}

/// Task #69: the bar follows the selection. `s start` is there on a task that
/// would start and not on one that is done, in the list and while reading.
#[test]
fn the_bar_offers_s_only_on_a_task_that_would_start() {
    let mut done = task(43, "Publish API docs", "w", "M", 6.0, &[]);
    done["status"] = serde_json::json!("done");
    let open = task(42, "Ship the freeze", "w", "H", 11.8, &[]);
    let mut a = super::app_of(vec![open, done.clone()]);
    let bar = |a: &App| line_at(&draw(a, 100, 12), 11);
    assert!(bar(&a).contains("s start"), "{}", bar(&a));
    a.on_key(press(KeyCode::Char('j')));
    assert!(!bar(&a).contains("s start"), "{}", bar(&a));
    a.on_key(press(KeyCode::Enter));
    a.set_detail(&uid(43), Ok(done));
    assert!(!bar(&a).contains("s start"), "{}", bar(&a));
}

/// Task #69: a scope with no task in it takes the way out and the help, says so
/// on the bar, and answers nothing else.
#[test]
fn an_empty_scope_answers_only_the_keys_on_its_bar() {
    let keys = tui::testing::Input::Keys;
    tui::testing::assert_table_agrees("empty scope", SCOPE_EMPTY_KEYS, keys, &|ev| {
        let mut a = super::app_of(Vec::new());
        let action = a.on_key(ev);
        action.is_some() || a.help_open() || a.mode() != Mode::List || a.status.is_some()
    });
    let bar = line_at(&draw(&super::app_of(Vec::new()), 100, 12), 11);
    assert_eq!(bar.trim(), "? keys   q leave");
}

/// The hint that ends the strip leaves no gutter after it, so the work
/// chooser says how to search in a window of 56 columns (task #167).
#[test]
fn the_chooser_names_its_search_at_56_columns() {
    let strip = tui::testing::strip(CHOOSE_KEYS, 56, None, true);
    assert!(strip.contains("/ search"), "{strip:?}");
}
