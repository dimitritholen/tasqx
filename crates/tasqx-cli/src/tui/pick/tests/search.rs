//! The query: how it narrows and ranks, how it is edited, and what it leaves
//! selected.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{app, app_of, ctrl, draw, ids, line_at, press, search, task, typed};
use crate::tui::list::Mode;
use crate::tui::pick::Action;

/// D124: `/` is the only way into the query, and there every letter is a
/// letter — `j`, `k`, `q` and `s` type themselves rather than moving,
/// quitting or starting a task mid-word.
#[test]
fn slash_opens_the_search_where_every_letter_types() {
    let mut a = app();
    assert_eq!(a.on_key(press(KeyCode::Char('/'))), None);
    assert_eq!(a.mode(), Mode::Search);
    for c in ['j', 'k', 'q', 's'] {
        assert_eq!(a.on_key(press(KeyCode::Char(c))), None, "`{c}` acted");
    }
    assert_eq!(a.ls.query, "jkqs");
    assert_eq!(a.mode(), Mode::Search, "q must not leave the search");
}

/// `s` on a search that matches nothing must not start anything — above all
/// not whatever sat at index 0 of the unfiltered list.
#[test]
fn s_on_a_search_that_matches_nothing_starts_nothing() {
    let mut a = app();
    search(&mut a, "zzzz");
    a.on_key(press(KeyCode::Enter));
    assert!(ids(&a).is_empty(), "the fixture query must match nothing");
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    assert!(a.selected().is_none());
}

/// The query narrows by SUBSEQUENCE, and whitespace splits it into terms that
/// must all match.
#[test]
fn the_query_narrows_by_subsequence_and_ands_its_terms() {
    let mut a = app();
    assert_eq!(ids(&a), vec![42, 43, 47, 55], "an empty query matches all");
    search(&mut a, "wac");
    assert_eq!(
        ids(&a),
        vec![47],
        "a subsequence of `Write API conformance`"
    );

    // The terms run in the OPPOSITE order to the text, which is what makes
    // this falsifiable: read as one literal subsequence, `test api` matches
    // nothing. Only an intersection of two terms finds #47.
    let mut b = app();
    search(&mut b, "test api");
    assert_eq!(ids(&b), vec![47]);

    let mut c = app();
    search(&mut c, "API");
    let mut got = ids(&c);
    got.sort_unstable();
    assert_eq!(got, vec![42, 43, 47], "matching is case-insensitive");

    let mut d = app();
    search(&mut d, "55");
    assert_eq!(ids(&d), vec![55], "the short_id is searchable");
    let mut e = app();
    search(&mut e, "home");
    assert_eq!(ids(&e), vec![55], "the project is searchable");
}

/// #203: the best match goes on top whatever order the store handed in.
#[test]
fn ranking_promotes_the_contiguous_match_over_a_scattered_one_regardless_of_input_order() {
    let mut a = app_of(vec![
        task(
            10,
            "Random unrelated meeting notes for email marketing",
            "work",
            "H",
            9.9,
            &["misc"],
        ),
        task(
            90,
            "Fix the memory leak in the parser",
            "work",
            "L",
            2.0,
            &["bugfix"],
        ),
    ]);
    search(&mut a, "mem");
    assert_eq!(ids(&a), vec![90, 10]);
}

/// D124, D121's finding brought to pick: the word the reader typed outranks
/// the same letters scattered through another word, and it outranks them from
/// the project too.
#[test]
fn a_query_found_whole_outranks_its_letters_scattered() {
    let mut a = app_of(vec![
        task(1, "Fix punctuation in emails", "work", "H", 9.0, &[]),
        task(2, "House style", "tasqx-tui-restyle", "L", 1.0, &[]),
    ]);
    search(&mut a, "tui");
    assert_eq!(ids(&a), vec![2, 1], "scattered letters outranked the word");
}

/// Narrowing keeps the highlight on the task it was already on (D55).
///
/// The fixture's query moves the highlighted task OFF the top of the ranking
/// and asserts that it did: a cursor that simply reset to 0 would pass a
/// fixture where the task also ranks first, which is how the memory browser's
/// version of this test once went silent (D121).
#[test]
fn narrowing_keeps_the_highlight_on_the_same_task() {
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.selected().map(|r| r.short_id), Some(47));
    search(&mut a, "s");
    assert_ne!(
        ids(&a)[0],
        47,
        "the fixture no longer moves #47 off the top"
    );
    assert_eq!(
        a.selected().map(|r| r.short_id),
        Some(47),
        "the cursor followed the index"
    );

    // And when the highlighted task falls out of the set, the cursor lands
    // inside the new one rather than past its end.
    typed(&mut a, " home");
    assert_eq!(ids(&a), vec![55]);
    assert_eq!(a.selected().map(|r| r.short_id), Some(55));
}

/// `s` names the highlighted task of the NARROWED list, never the unfiltered
/// row at the same index — which would start an unrelated task.
#[test]
fn s_starts_the_highlighted_task_of_the_narrowed_list() {
    let mut a = app();
    search(&mut a, "s");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Down));
    let expected = ids(&a)[2];
    assert_ne!(expected, 47, "narrowed and unfiltered index 2 must differ");
    assert_eq!(
        a.on_key(press(KeyCode::Char('s'))),
        Some(Action::Start { short_id: expected })
    );
}

/// Enter or Esc leave the search with the filter kept; Esc again clears it,
/// and only then does Esc leave (D121(b)).
#[test]
fn enter_or_esc_leaves_the_search_with_the_filter_kept_and_esc_again_clears_it() {
    for leave in [KeyCode::Enter, KeyCode::Esc] {
        let mut a = app();
        search(&mut a, "api");
        assert_eq!(a.on_key(press(leave)), None);
        assert_eq!(a.mode(), Mode::List);
        assert_eq!(a.ls.query, "api", "{leave:?} dropped the filter");
        assert_eq!(ids(&a).len(), 3);
        assert_eq!(a.on_key(press(KeyCode::Esc)), None, "the first esc clears");
        assert_eq!(ids(&a), vec![42, 43, 47, 55], "clearing restores all");
        assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Cancel));
    }
}

/// Ctrl-U and Ctrl-W edit the query the readline way.
#[test]
fn ctrl_u_and_ctrl_w_edit_the_query_the_readline_way() {
    let mut a = app();
    search(&mut a, "publish api docs");
    a.on_key(ctrl('w'));
    assert_eq!(a.ls.query, "publish api ");
    a.on_key(ctrl('w'));
    assert_eq!(a.ls.query, "publish ", "ctrl-w eats the space it exposed");
    a.on_key(ctrl('u'));
    assert!(a.ls.query.is_empty());
    assert_eq!(a.matches().len(), a.rows().len());
}

/// Backspace edits the query and the match list follows it back out.
#[test]
fn backspace_widens_the_match_list_again() {
    let mut a = app();
    search(&mut a, "apix");
    assert!(ids(&a).is_empty());
    a.on_key(press(KeyCode::Backspace));
    assert_eq!(a.ls.query, "api");
    assert_eq!(ids(&a).len(), 3, "the list did not widen back");
}

/// Spaces alone filter nothing, so leaving the search on them applies no
/// filter and leaves Esc nothing to clear.
#[test]
fn a_blank_query_is_not_an_applied_filter() {
    let mut a = app();
    search(&mut a, "  ");
    a.on_key(press(KeyCode::Enter));
    let head = line_at(&draw(&a, 80, 24), 0);
    assert!(
        !head.contains("applied") && head.contains("4 tasks"),
        "{head}"
    );
    assert_eq!(a.on_key(press(KeyCode::Esc)), Some(Action::Cancel));
}

/// A search that matched nothing can be taken back: the candidate the reader
/// was on returns, by Backspace, by Ctrl+W and by Ctrl+U, not the first row.
#[test]
fn leaving_a_zero_match_query_restores_the_same_task() {
    let edits: [(&str, KeyEvent, usize); 3] = [
        ("apiq", press(KeyCode::Backspace), 3),
        ("api zzz", ctrl('w'), 3),
        ("api zzz", ctrl('u'), 4),
    ];
    for (query, key, kept) in edits {
        let mut a = app();
        a.on_key(press(KeyCode::Down));
        a.on_key(press(KeyCode::Down));
        assert_eq!(a.selected().map(|r| r.short_id), Some(47));
        search(&mut a, query);
        assert!(a.selected().is_none(), "{query:?} still selects a task");
        a.on_key(key);
        assert_eq!(ids(&a).len(), kept, "{query:?}");
        assert_eq!(a.selected().map(|r| r.short_id), Some(47), "{query:?}");
    }
    // A match moved to, or kept with Enter, is the reader's task from then on.
    for choose in [KeyCode::Down, KeyCode::Enter] {
        let mut a = app();
        a.on_key(press(KeyCode::End));
        search(&mut a, "api");
        a.on_key(press(choose));
        let id = a.selected().unwrap().short_id;
        a.on_key(press(KeyCode::Char('/')));
        a.on_key(ctrl('u'));
        assert_eq!(a.selected().map(|r| r.short_id), Some(id), "{choose:?}");
    }
    // Applied and then cleared with Esc, the same as Ctrl+U.
    let mut a = app();
    a.on_key(press(KeyCode::Down));
    search(&mut a, "zzqx");
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.selected().map(|r| r.short_id), Some(43));
}

/// With no match there is no task to act on: not by Enter, not by `s`, in
/// either screen, typing or applied.
#[test]
fn a_zero_match_query_opens_and_starts_nothing() {
    for choose in [false, true] {
        let mut a = app();
        if choose {
            a = a.choosing(Some(47));
        }
        search(&mut a, "zzqx");
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        assert_eq!(a.on_key(press(KeyCode::Enter)), None);
        assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
        assert_eq!(a.mode(), Mode::List);
        assert_eq!(a.wanted(), None);
    }
}

/// Windows reports AltGr as Ctrl+Alt, so a character that needs it is text in
/// the search (task #168), while plain Ctrl chords stay chords and the list
/// takes neither for a command.
#[test]
fn an_altgr_character_types_and_a_ctrl_chord_does_not() {
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    let mut a = app();
    search(&mut a, "a");
    for c in ['@', '\\', '{', '}', '[', ']', '|', '€', 'ś'] {
        a.on_key(KeyEvent::new(KeyCode::Char(c), altgr));
    }
    assert_eq!(a.ls.query, "a@\\{}[]|€ś");
    a.on_key(ctrl('x'));
    assert_eq!(
        a.ls.query, "a@\\{}[]|€ś",
        "a control chord typed its letter"
    );
    a.on_key(ctrl('u'));
    assert_eq!(a.ls.query, "");
    assert_eq!(a.on_key(ctrl('c')), Some(Action::Cancel));
    let mut a = app();
    assert_eq!(a.on_key(KeyEvent::new(KeyCode::Char('s'), altgr)), None);
}
