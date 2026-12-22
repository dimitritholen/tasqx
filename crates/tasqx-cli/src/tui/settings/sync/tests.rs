//! Connecting, syncing and disconnecting, key by key.

use super::super::tests::{
    all_text, app, ask, chord, connected, draw, draw_at, field, in_mode, one_line, press, row_of,
};
use super::*;
use ratatui::crossterm::event::KeyModifiers;

/// `c` lists what `list_on` found; with none, the screen says so and never
/// opens an empty picker nobody could act on.
#[test]
fn c_with_no_connector_on_path_reports_it_instead_of_an_empty_picker() {
    let mut a = app();
    assert_eq!(
        a.on_key(press(KeyCode::Char('c'))),
        Some(Action::SyncListConnectors)
    );
    a.sync_names_found(Vec::new());
    assert_eq!(a.mode, Mode::Browse);
    assert!(a.status.contains("no tasqx-remote-"), "{}", a.status);
}

/// `c`, a name chosen, asks the caller to `describe` it; the reply
/// becomes the form, ready for input at its first field.
#[test]
fn choosing_a_connector_opens_its_form_on_the_first_field() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('c')));
    a.sync_names_found(vec!["dir".to_string(), "r2".to_string()]);
    assert_eq!(
        a.mode,
        Mode::SyncPick {
            names: vec!["dir".into(), "r2".into()],
            cursor: 0
        }
    );
    a.on_key(press(KeyCode::Down));
    let act = a.on_key(press(KeyCode::Enter));
    assert_eq!(
        act,
        Some(Action::SyncDescribe {
            name: "r2".to_string()
        })
    );

    a.sync_form_ready(
        "r2".to_string(),
        vec![field("path", false), field("token", true)],
    );
    let Mode::SyncForm(form) = &a.mode else {
        panic!("expected a form: {:?}", a.mode);
    };
    assert_eq!(form.connector, "r2");
    assert_eq!(form.cursor, 0);
    assert_eq!(form.len(), 4, "two fields plus the passphrase twice");
}

/// Typing fills the field under the cursor; a secret field's own value is
/// tracked the same way (masking is a render concern, tested below), and
/// Tab/Down move forward one field at a time.
#[test]
fn typing_fills_the_focused_field_and_tab_moves_on() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('c')));
    a.sync_names_found(vec!["dir".to_string()]);
    a.on_key(press(KeyCode::Enter));
    a.sync_form_ready("dir".to_string(), vec![field("path", false)]);

    for c in "/srv/sync".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    a.on_key(press(KeyCode::Tab));
    for c in "hunter2".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert_eq!(form.fields[0].value, "/srv/sync");
    assert_eq!(form.passphrase, "hunter2");
    assert_eq!(form.cursor, 1);

    a.on_key(press(KeyCode::Backspace));
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert_eq!(form.passphrase, "hunter");
}

/// Enter on the last field submits only once the two passphrases agree
/// and neither is empty — the same two checks `sync setup`'s own prompt
/// makes, just made here before a byte reaches anything.
#[test]
fn submitting_checks_the_passphrase_locally_before_asking_the_caller() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('c')));
    a.sync_names_found(vec!["dir".to_string()]);
    a.on_key(press(KeyCode::Enter));
    a.sync_form_ready("dir".to_string(), vec![field("path", false)]);

    // path (cursor 0) -> passphrase (cursor 1) -> passphrase again
    // (cursor 2, the last field). Only an Enter pressed AT the last field
    // checks anything; the two before it just move the cursor on, one
    // field at a time, same as Tab.
    for c in "/srv".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    // Both passphrase fields are still empty here: refused locally, the
    // form stays open.
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert!(form.error.as_deref().unwrap().contains("character"));
    assert_eq!(form.error_at, Some(1), "said at the passphrase field");
    assert_eq!(form.cursor, 1, "with the cursor on it");

    for c in "correct horse".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    a.on_key(press(KeyCode::Down)); // on to confirm it
    for c in "correct horsE".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    assert_eq!(a.on_key(press(KeyCode::Enter)), None);
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert!(form.error.as_deref().unwrap().contains("differ"));

    // Fix the second one and submit for real.
    for _ in 0.."correct horsE".chars().count() {
        a.on_key(press(KeyCode::Backspace));
    }
    for c in "correct horse".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    let act = a.on_key(press(KeyCode::Enter));
    assert_eq!(
        act,
        Some(Action::SyncSubmit {
            name: "dir".to_string(),
            values: BTreeMap::from([("path".to_string(), "/srv".to_string())]),
            secret: Vec::new(),
            passphrase: "correct horse".to_string(),
        })
    );
}

/// A connector's own `ok: false` is shown INLINE, at the field it is
/// about, and the form is kept open with its public fields as typed. What
/// is secret is cleared: it was handed over, and is not kept (D323).
#[test]
fn a_rejected_setup_keeps_the_form_open_with_the_error_at_the_field() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('c')));
    a.sync_names_found(vec!["dir".to_string()]);
    a.on_key(press(KeyCode::Enter));
    a.sync_form_ready("dir".to_string(), vec![field("path", false)]);
    for c in "relative/dir".chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    for _ in 0..2 {
        a.on_key(press(KeyCode::Tab));
        for c in "correct horse".chars() {
            a.on_key(press(KeyCode::Char(c)));
        }
    }
    a.sync_setup_failed(
        "dir refused these settings: is not an absolute path".to_string(),
        true,
    );
    let Mode::SyncForm(form) = &a.mode else {
        panic!("the form must stay open on a rejection");
    };
    assert_eq!(
        form.fields[0].value, "relative/dir",
        "nothing typed is lost"
    );
    assert!(form.error.as_ref().unwrap().contains("absolute"));
    assert_eq!((form.cursor, form.error_at), (0, Some(0)));
    assert_eq!((&*form.passphrase, &*form.passphrase_again), ("", ""));
    for (w, h) in [(40, 12), (56, 16), (80, 24)] {
        let buf = draw_at(&a, w, h);
        let folder = row_of(&buf, "▸ PATH");
        assert!(
            row_of(&buf, "refused these") == folder + 1,
            "{w}x{h}: not at the field:\n{}",
            all_text(&buf)
        );
    }
}

/// With more than one field, the one the message names, by its key or its
/// label, gets it. When it names none, or two, or was no refusal at all,
/// it stands above the keys and the cursor goes to the first thing that
/// has to be typed again.
#[test]
fn an_error_stands_at_the_field_it_names_and_nowhere_when_it_names_none() {
    let try_with = |message: &str, refused: bool| {
        let mut a = app();
        a.sync_form_ready(
            "r2".into(),
            vec![
                field("account_id", false),
                field("bucket", false),
                field("secret_access_key", true),
            ],
        );
        if let Mode::SyncForm(form) = &mut a.mode {
            for i in 0..form.len() {
                *form.value_mut(i) = format!("typed{i}");
            }
        }
        a.sync_setup_failed(message.into(), refused);
        let Mode::SyncForm(form) = &a.mode else {
            panic!("left the form")
        };
        assert_eq!(form.fields[0].value, "typed0");
        assert_eq!(form.fields[1].value, "typed1");
        assert_eq!(form.fields[2].value, "", "a secret was kept");
        assert_eq!((&*form.passphrase, &*form.passphrase_again), ("", ""));
        (form.cursor, form.error_at)
    };
    assert_eq!(try_with("bucket is empty", true), (1, Some(1)));
    assert_eq!(try_with("no such BUCKET", true), (1, Some(1)));
    assert_eq!(try_with("buckets are full", true), (2, None));
    assert_eq!(try_with("account_id or bucket", true), (2, None));
    assert_eq!(try_with("HTTP 403", true), (2, None));
    assert_eq!(try_with("bucket: the program crashed", false), (2, None));
}

/// A successful setup replaces the Sync section and closes the form.
#[test]
fn a_successful_setup_replaces_the_sync_section() {
    let mut a = app();
    a.on_key(press(KeyCode::Char('c')));
    a.sync_names_found(vec!["dir".to_string()]);
    a.on_key(press(KeyCode::Enter));
    a.sync_form_ready("dir".to_string(), Vec::new());
    a.sync_setup_ok(SyncInfo {
        connector: Some("dir".to_string()),
        version: None,
        synced_relative: None,
        encrypted: true,
        key_file: true,
        ..SyncInfo::default()
    });
    assert_eq!(a.mode, Mode::Browse);
    assert_eq!(a.sync.connector.as_deref(), Some("dir"));
    assert!(a.status.contains("connected to dir"));
}

/// `s` with nothing set up yet is refused locally, with a hint; set up,
/// it asks the caller to run the sync and shows a one-line result.
#[test]
fn s_asks_for_a_sync_only_once_set_up() {
    let mut a = app();
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), None);
    assert!(a.status.contains("press c to connect"), "{}", a.status);

    a.sync.connector = Some("dir".to_string());
    assert_eq!(a.on_key(press(KeyCode::Char('s'))), Some(Action::SyncNow));
    assert_eq!(a.status, "syncing…");

    a.sync_now_done(
        SyncInfo {
            connector: Some("dir".to_string()),
            version: Some("abcd1234".to_string()),
            synced_relative: Some("today".to_string()),
            encrypted: true,
            key_file: true,
            ..SyncInfo::default()
        },
        "synced, pushed abcd1234".to_string(),
        Vec::new(),
    );
    assert_eq!(a.status, "synced, pushed abcd1234");
    assert_eq!(a.sync.version.as_deref(), Some("abcd1234"));

    a.sync_now_failed("the link dropped".to_string(), Vec::new());
    assert!(a.status.contains("the link dropped"));
}

/// `d` confirms before disconnecting, and any key but `y` cancels without
/// touching the Sync section.
#[test]
fn d_confirms_before_disconnecting_and_anything_but_y_cancels() {
    let mut a = app();
    a.sync.connector = Some("dir".to_string());
    ask(&mut a);
    assert_eq!(a.mode, Mode::SyncConfirmDisconnect);

    assert_eq!(a.on_key(press(KeyCode::Esc)), None);
    assert_eq!(a.mode, Mode::Browse);
    assert_eq!(a.sync.connector.as_deref(), Some("dir"), "nothing changed");

    ask(&mut a);
    draw(&a);
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        Some(Action::SyncDisconnect)
    );
    a.sync_disconnected();
    assert_eq!(a.mode, Mode::Browse);
    assert_eq!(a.sync, SyncInfo::default());
    assert!(a.status.contains("remote itself is untouched"));
}

/// Windows reports AltGr as ctrl+alt: a backslash typed on a German
/// keyboard is a character of the path.
#[test]
fn altgr_types_into_the_form() {
    let mut a = app();
    a.sync_form_ready("dir".into(), vec![field("path", false)]);
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    a.on_key(KeyEvent::new(KeyCode::Char('\\'), altgr));
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert_eq!(form.fields[0].value, "\\");
}

/// Only y and Y disconnect. Every other key keeps sync and says so.
#[test]
fn only_y_and_shift_y_disconnect() {
    for c in (' '..='~').filter(|c| !matches!(c, 'y' | 'Y')) {
        let mut a = in_mode("confirm");
        assert_eq!(a.on_key(press(KeyCode::Char(c))), None, "{c:?}");
        assert_eq!(a.mode, Mode::Browse, "{c:?}");
        assert_eq!(a.status, "kept sync through dir");
    }
    for c in ['y', 'Y'] {
        let mut a = in_mode("confirm");
        let act = a.on_key(press(KeyCode::Char(c)));
        assert_eq!(act, Some(Action::SyncDisconnect));
    }
}

/// A sync state that cannot be read is not "not set up": the line says
/// unreadable, `s` asks the sync for the reason, and `d` gives it.
#[test]
fn an_unreadable_sync_state_is_not_reported_as_not_set_up() {
    let mut a = app();
    a.sync.problem = Some("sync: tasks.db.sync.json is not a valid sync state".into());
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(text.contains("SYNC unreadable: sync:"), "{text}");
    assert!(!text.contains("not set up"), "{text}");
    ask(&mut a);
    assert_eq!(a.mode, Mode::Browse);
    assert!(a.status.contains("not a valid sync state"));
    let act = a.on_key(press(KeyCode::Char('s')));
    assert_eq!(act, Some(Action::SyncNow));
}

/// A question that was never drawn has no answer.
#[test]
fn a_question_nobody_saw_is_not_answered() {
    let mut a = in_mode("browse");
    ask(&mut a);
    assert_eq!(a.on_key(press(KeyCode::Char('y'))), None);
    assert!(a.is_asking());
}

/// At the floor the question does not fit: `y` does nothing until every
/// line of it was on screen, the strip does not offer it, and scrolling
/// back does not take it away again. A new width wraps the words anew, so
/// the reading starts over.
#[test]
fn y_answers_only_once_every_consequence_was_on_screen() {
    for name in ["dir", "r2", "harbor"] {
        let mut a = app();
        a.sync = connected(name);
        a.sync.target = Some("/srv/machines/shared/everyone/harbor/tasqx".into());
        ask(&mut a);
        let mut seen = String::new();
        let mut steps = 0;
        loop {
            let buf = draw_at(&a, 40, 12);
            let text = one_line(&buf);
            let end = text.contains("removed here.");
            assert_eq!(text.contains("y/Y disconnect"), end, "{name}: {text}");
            assert_eq!(text.contains("j/k read on"), !end, "{name}: {text}");
            assert!(text.contains(" of "), "{name}: no range: {text}");
            seen.push_str(&text);
            if end {
                break;
            }
            assert_eq!(a.on_key(press(KeyCode::Char('y'))), None, "{name}: {text}");
            assert!(a.is_asking() && a.status.contains("read to the end"));
            a.on_key(press(KeyCode::Char('j')));
            steps += 1;
            assert!(steps < 40, "{name}: the end never came");
        }
        assert!(steps > 0, "{name} fits, so this proves nothing");
        for says in ["Connected", "Target", "Removes", "Remote", "Keeps"] {
            assert!(seen.contains(says), "{name}: {says}");
        }
        a.on_key(press(KeyCode::Char('k')));
        draw_at(&a, 40, 12);
        assert!(a.question.is_read(), "scrolling back unread it");
        draw_at(&a, 41, 12);
        assert_eq!(a.on_key(press(KeyCode::Char('y'))), None, "a new width");
        for _ in 0..40 {
            a.on_key(press(KeyCode::Down));
            draw_at(&a, 41, 12);
        }
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            Some(Action::SyncDisconnect)
        );
        assert_eq!(a.status, "disconnecting…");
    }
}

/// A disconnect that stopped halfway leaves something: the screen says
/// what, and `d` is still there to finish it.
#[test]
fn a_half_finished_disconnect_says_what_is_left_and_d_finishes_it() {
    let mut a = in_mode("confirm");
    a.sync_disconnect_failed(connected("dir"), "the key is in use".into());
    let nothing = "not disconnected: nothing was removed, d tries again. the key is in use";
    assert_eq!(a.status, nothing);
    let record = SyncInfo {
        encrypted: false,
        key_file: false,
        ..connected("dir")
    };
    a.sync_disconnect_failed(record, "why".into());
    assert!(a.status.contains("this store's sync record is still there"));

    let left = SyncInfo {
        key_file: true,
        ..SyncInfo::default()
    };
    a.sync_disconnect_failed(left, "why".into());
    assert!(a.status.contains("the saved passphrase is still there"));
    a.status.clear();
    let text = one_line(&draw_at(&a, 56, 16));
    assert!(
        text.contains("saved passphrase left · d removes it"),
        "{text}"
    );
    assert!(!text.contains("not set up"), "{text}");
    ask(&mut a);
    let text = one_line(&draw_at(&a, 56, 16));
    assert!(text.contains("Remove the saved passphrase?"), "{text}");
    assert!(text.contains("open only with this passphrase"), "{text}");
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        Some(Action::SyncDisconnect)
    );
}

/// Nothing that holds what was typed prints it.
#[test]
fn debug_output_holds_no_typed_value() {
    let mut a = app();
    a.sync_form_ready("x".into(), vec![field("path", false), field("token", true)]);
    if let Mode::SyncForm(form) = &mut a.mode {
        for i in 0..form.len() {
            *form.value_mut(i) = "hunter2".into();
        }
        form.cursor = form.len() - 1;
        let field = format!("{:?} {:#?}", form.fields[1], form);
        assert!(
            !field.contains("hunter2") && field.contains("token"),
            "{field}"
        );
    }
    let mode = format!("{:?} {:#?}", a.mode, a.mode);
    assert!(!mode.contains("hunter2"), "{mode}");
    let action = a.on_key(press(KeyCode::Enter)).expect("submits");
    let said = format!("{action:?} {action:#?}");
    assert!(
        !said.contains("hunter2") && said.contains("SyncSubmit"),
        "{said}"
    );
}

/// Pasted text goes into the focused field, whole. One with a control
/// character goes nowhere, and says so; outside the form a paste is
/// nothing.
#[test]
fn a_paste_is_text_for_the_focused_field_and_nothing_else() {
    let typed = |a: &App| match &a.mode {
        Mode::SyncForm(f) => (f.fields[0].value.clone(), f.passphrase.clone(), f.cursor),
        m => panic!("left the form: {m:?}"),
    };
    let mut a = app();
    a.sync_form_ready("dir".into(), vec![field("path", false)]);
    a.paste("/srv/q?yd 日本 🦀");
    assert_eq!(typed(&a), ("/srv/q?yd 日本 🦀".into(), String::new(), 0));
    for bad in ["one\ntwo", "one\ttwo", "\x1b", "a\u{9b}31m", "\r\n"] {
        a.paste(bad);
        assert_eq!(typed(&a), ("/srv/q?yd 日本 🦀".into(), String::new(), 0));
        let text = one_line(&draw_at(&a, 80, 24));
        assert!(text.contains("Not entered: the text holds"), "{text}");
    }
    a.on_key(press(KeyCode::Char('x')));
    assert!(!one_line(&draw_at(&a, 80, 24)).contains("Not entered"));

    for mode in ["browse", "pick", "sync pick", "confirm"] {
        let mut a = in_mode(mode);
        let before = a.mode.clone();
        a.paste("yqd\n");
        assert_eq!(a.mode, before, "{mode}");
    }
}

/// AltGr is ctrl+alt on Windows, for every character: `c` too, which was
/// taken for Ctrl-C and closed the screen.
#[test]
fn ctrl_alt_c_is_a_character_and_ctrl_c_still_leaves() {
    let mut a = app();
    a.sync_form_ready("dir".into(), vec![field("path", false)]);
    let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    assert_eq!(a.on_key(chord('c', altgr)), None);
    let Mode::SyncForm(form) = &a.mode else {
        panic!("left the form");
    };
    assert_eq!(form.fields[0].value, "c");
    assert_eq!(
        a.on_key(chord('c', KeyModifiers::CONTROL)),
        Some(Action::Quit)
    );
}
