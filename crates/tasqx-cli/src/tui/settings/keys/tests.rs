//! The key tables against the handler, the strip and the help.

use ratatui::crossterm::event::KeyCode;

use super::super::tests::{all_text, app, draw_at, in_mode, line_at, one_line, press};
use super::super::SyncInfo;
use super::*;

/// D302, #35: each mode's strip is drawn from a key table, and each table
/// agrees with the handler both ways — every key it names does something,
/// and every key it leaves out does nothing: outside the form, which types
/// printable keys, and the question, which answers every key.
#[test]
fn every_mode_s_key_table_and_its_handler_agree() {
    let state = |a: &App| {
        (
            (a.selected, a.mode.clone(), a.status.clone()),
            (a.help_open(), a.question.scroll.get()),
            format!("{:?}", a.mode),
        )
    };
    use crate::tui::testing::Input;
    for (mode, table, input) in [
        ("browse", CONNECTED_KEYS, Input::Keys),
        ("pick", PICK_KEYS, Input::Keys),
        ("sync pick", SYNC_PICK_KEYS, Input::Keys),
        ("form", FORM_KEYS, Input::Text),
        ("form end", FORM_LAST_KEYS, Input::Text),
        ("confirm", CONFIRM_KEYS, Input::Any),
        ("confirm unread", CONFIRM_UNREAD_KEYS, Input::Any),
        ("renumbered", RENUMBERED_KEYS, Input::Keys),
        ("renumbered whole", RENUMBERED_WHOLE_KEYS, Input::Keys),
    ] {
        let a = in_mode(mode);
        let names = |t: &[Key]| t.iter().map(|k| k.keys).collect::<Vec<_>>();
        assert_eq!(
            names(keys_for(&a)),
            names(table),
            "{mode}: the fixture is not in the mode this table is for"
        );
        crate::tui::testing::assert_table_agrees(mode, table, input, &|ev| {
            let mut a = in_mode(mode);
            let before = state(&a);
            let action = a.on_key(ev);
            action.is_some() || state(&a) != before
        });
    }
}

/// #35: the strip names j/k and q, from the table, and a narrow window
/// drops whole hints, never half a word. It offers what the state of sync
/// leaves to do and nothing else, and keeps one sync key at 56 columns
/// (D323); the help keeps them all.
#[test]
fn the_strip_offers_what_can_run_and_drops_whole_hints() {
    let connected = SyncInfo {
        connector: Some("dir".into()),
        ..SyncInfo::default()
    };
    let key_left = SyncInfo {
        key_file: true,
        ..SyncInfo::default()
    };
    let unreadable = SyncInfo {
        problem: Some("why".into()),
        ..SyncInfo::default()
    };
    let sync_hints = ["c connect", "s sync", "d disconnect"];
    for (sync, offered, first) in [
        (SyncInfo::default(), &sync_hints[..1], "c connect"),
        (connected, &sync_hints[..], "s sync"),
        (key_left, &["c connect", "d disconnect"][..], "c connect"),
        (unreadable, &[][..], "enter edit"),
    ] {
        let mut a = app();
        a.sync = sync;
        let strip = |w: u16| line_at(&draw_at(&a, w, 20), 19);
        let wide = strip(120);
        for hint in ["j/k move", "enter edit", "? keys", "q quit"] {
            assert!(wide.contains(hint), "{hint:?} missing from {wide:?}");
        }
        for hint in sync_hints {
            assert_eq!(wide.contains(hint), offered.contains(&hint), "{wide:?}");
        }
        for w in [40u16, 56, 60, 80] {
            let narrow = strip(w);
            assert!(
                narrow.contains("q quit") && narrow.contains("enter edit"),
                "{w}: {narrow:?}"
            );
            assert!(w < 56 || narrow.contains(first), "{w}: {narrow:?}");
            let words: Vec<&str> = narrow.split_whitespace().collect();
            for pair in words.chunks(2) {
                let hint = pair.join(" ");
                assert!(
                    wide.contains(&hint),
                    "{w}: {hint:?} is not a whole hint: {narrow:?}"
                );
            }
        }
        let mut a = app();
        a.on_key(press(KeyCode::Char('?')));
        let help = one_line(&draw_at(&a, 100, 40));
        for says in ["sync now", "disconnect sync", "connect sync"] {
            assert!(help.contains(says), "{help}");
        }
    }
}

/// D302: `?` opens the help in the list and the pickers, not in the form
/// (where it types) or the question; closing it leaves the cursor, the
/// open picker and the preview as they were, and saves nothing.
#[test]
fn closing_the_help_restores_the_screen_behind_it() {
    for mode in ["browse", "pick", "sync pick", "renumbered"] {
        let mut a = in_mode(mode);
        let before = (
            a.selected,
            a.mode.clone(),
            a.preview_theme().map(str::to_string),
        );
        assert_eq!(a.on_key(press(KeyCode::Char('?'))), None);
        assert!(a.help_open(), "{mode}");
        let text = all_text(&draw_at(&a, 80, 24));
        assert!(
            text.contains("tasqx keys") && text.contains("settings"),
            "{text}"
        );
        assert_eq!(
            a.on_key(press(KeyCode::Enter)),
            None,
            "{mode}: enter saved behind the help"
        );
        assert!(!a.help_open());
        let after = (
            a.selected,
            a.mode.clone(),
            a.preview_theme().map(str::to_string),
        );
        assert_eq!(after, before, "{mode}");
    }
    let mut f = in_mode("form");
    f.on_key(press(KeyCode::Char('?')));
    assert!(!f.help_open(), "in the form ? is a character");
}
