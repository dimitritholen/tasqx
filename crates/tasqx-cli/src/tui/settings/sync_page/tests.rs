//! What sync looks like on the settings screen.

use ratatui::crossterm::event::KeyCode;
use tasqx_core::remote;

use super::super::tests::{
    all_text, app, ask, connected, draw, draw_at, field, in_mode, line_at, markers, one_line,
    press, row_of, SIZES,
};
use super::super::Mode;
use super::*;

/// The Sync section's status line, the confirm dialog and the form all
/// draw, and a secret field's value is masked on screen — never its
/// plain text, even mid-typing.
#[test]
fn the_sync_section_draws_status_form_and_confirm() {
    let mut a = app();
    a.sync.connector = Some("dir".to_string());
    a.sync.version = Some("abcd1234".to_string());
    a.sync.synced_relative = Some("today".to_string());
    a.sync.encrypted = true;
    a.sync.key_file = true;
    let buf = draw(&a);
    let text = all_text(&buf);
    assert!(text.contains("SYNC  dir"), "{text}");
    assert!(text.contains("abcd1234"), "{text}");
    assert!(text.contains("today"), "{text}");

    a.mode = Mode::SyncForm(SyncForm::new(
        "dir".to_string(),
        vec![field("path", false), field("token", true)],
    ));
    if let Mode::SyncForm(form) = &mut a.mode {
        form.fields[1].value = "s3cret".to_string();
    }
    let buf = draw(&a);
    let text = all_text(&buf);
    assert!(text.contains("connect dir"), "{text}");
    assert!(
        !text.contains("s3cret"),
        "a secret value must never be drawn: {text}"
    );
    assert!(text.contains("••••••") || text.contains("******"), "{text}");

    a.mode = Mode::SyncConfirmDisconnect;
    let buf = draw(&a);
    let text = all_text(&buf);
    assert!(text.contains("Disconnect this store from dir?"), "{text}");
    assert!(text.contains("not touched"), "{text}");
}

/// #78: the highlighted connector says what it is for, and the setting
/// behind the list says nothing.
#[test]
fn the_connector_list_guides_and_drops_the_setting_help() {
    for (w, h) in SIZES {
        let mut a = app();
        a.on_key(press(KeyCode::Char('c')));
        a.sync_names_found(vec!["dir".into(), "r2".into(), "harbor".into()]);
        for says in [
            "in a folder every machine can reach",
            "in a Cloudflare R2 bucket",
            "tasqx-remote-harbor, a connector that does not come with tasqx",
        ] {
            let buf = draw_at(&a, w, h);
            let text = one_line(&buf);
            assert!(text.contains(says), "{w}x{h}: {text}");
            assert!(!text.contains("Terminal theme"), "{w}x{h}: {text}");
            assert_eq!(markers(&buf), 1);
            a.on_key(press(KeyCode::Down));
        }
    }
}

/// One remote per store (D201): choosing another one says what it takes
/// the place of, before anything is written.
#[test]
fn connecting_over_a_connected_store_says_it_replaces_it() {
    let mut a = in_mode("sync pick");
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(text.contains("Connecting r2 takes its place"), "{text}");
    a.on_key(press(KeyCode::Up));
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(text.contains("already syncs through dir"), "{text}");
}

/// #78: folder, passphrase and confirmation stay on screen together, the
/// focused one alone is marked and explained, and the last says that Enter
/// connects.
#[test]
fn the_dir_form_keeps_its_fields_together_and_marks_the_focused_one() {
    let labels = ["Folder", "Sync passphrase", "Confirm passphrase"];
    let help = ["enter path", "Encrypts every snapshot", "once more"];
    for (w, h) in SIZES {
        let mut a = app();
        let folder = remote::Field {
            label: "Folder".into(),
            ..field("path", false)
        };
        a.sync_form_ready("dir".into(), vec![folder]);
        for at in 0..3 {
            let buf = draw_at(&a, w, h);
            for l in labels {
                row_of(&buf, l);
            }
            assert_eq!(markers(&buf), 1);
            assert!(line_at(&buf, row_of(&buf, "▸")).contains(labels[at]));
            assert!(one_line(&buf).contains(help[at]), "{}", all_text(&buf));
            assert_eq!(
                line_at(&buf, h - 1).contains("enter connect"),
                at == 2,
                "{}",
                line_at(&buf, h - 1)
            );
            a.on_key(press(KeyCode::Tab));
        }
        a.on_key(press(KeyCode::BackTab));
        let buf = draw_at(&a, w, h);
        assert!(line_at(&buf, row_of(&buf, "▸")).contains(labels[1]));
    }
}

/// A form longer than the window follows its cursor; the focused field
/// used to be drawn below the fold.
#[test]
fn a_form_longer_than_the_window_keeps_the_focused_field_on_screen() {
    let mut a = app();
    let fields = (0..9).map(|i| field(&format!("f{i}"), false)).collect();
    a.sync_form_ready("x".into(), fields);
    for i in 0..9 {
        let buf = draw_at(&a, 40, 12);
        assert!(line_at(&buf, row_of(&buf, "▸")).contains(&format!("F{i}")));
        a.on_key(press(KeyCode::Down));
    }
}

/// A folder wider than the field keeps its end and the caret in view, with
/// the whole path underneath; Esc drops everything typed.
#[test]
fn a_long_folder_shows_its_end_and_esc_discards_the_form() {
    let mut a = app();
    a.sync_form_ready("dir".into(), vec![field("path", false)]);
    let path = "/srv/machines/shared/everyone/harbor/planning/tasqx-sync";
    for c in path.chars() {
        a.on_key(press(KeyCode::Char(c)));
    }
    let buf = draw_at(&a, 56, 16);
    let row = line_at(&buf, row_of(&buf, "▸"));
    assert!(row.contains("tasqx-sync▏") && row.contains('…'), "{row}");
    assert!(all_text(&buf).replace(['\n', ' '], "").contains(path));
    assert_eq!(a.on_key(press(KeyCode::Esc)), None);
    a.sync_form_ready("dir".into(), vec![field("path", false)]);
    assert!(!all_text(&draw_at(&a, 56, 16)).contains("tasqx-sync"));
}

/// #78: at every supported size the question names the target and its last
/// sync, what goes, what stays and the remote, with no setting help and no
/// result left over from before it.
#[test]
fn the_disconnect_question_says_what_goes_and_what_stays() {
    for (w, h) in SIZES {
        for synced in [None, Some("2d ago".to_string())] {
            let mut a = app();
            a.sync = SyncInfo {
                connector: Some("dir".into()),
                version: synced.as_ref().map(|_| "abcd1234".into()),
                synced_relative: synced.clone(),
                encrypted: true,
                key_file: true,
                ..SyncInfo::default()
            };
            a.sync_now_failed("the link dropped".into(), Vec::new());
            ask(&mut a);
            let text = one_line(&draw_at(&a, w, h));
            let last = match synced {
                None => "dir, never synced",
                Some(_) => "dir, synced 2d ago (version abcd1234)",
            };
            for says in [
                "Disconnect this store from dir?",
                last,
                "store's sync record and its saved passphrase",
                "not touched",
                "the folder setting of the dir connector",
                "open only with this passphrase",
                "y/Y disconnect",
                "esc cancel",
            ] {
                // The words, whatever line they wrapped onto.
                assert!(text.contains(says), "{w}x{h}: {says:?} not in {text}");
            }
            assert!(!text.contains("Terminal theme"), "{text}");
            assert!(!text.contains("link dropped"), "{text}");
        }
    }
}

/// The Sync line drops whole facts from the right, never half a word.
#[test]
fn the_sync_line_drops_whole_facts() {
    let sync = SyncInfo {
        connector: Some("dir".into()),
        version: Some("abcd1234".into()),
        synced_relative: Some("today".into()),
        encrypted: true,
        key_file: true,
        ..SyncInfo::default()
    };
    let fit = |room| sync_facts(&sync, room, "  ·  ", true);
    assert_eq!(fit(60), "dir  ·  synced today  ·  version abcd1234");
    assert_eq!(fit(30), "dir  ·  synced today");
    assert_eq!(fit(10), "dir");
}

/// The question names where the snapshots are, or says that it cannot, and
/// what each connector keeps on this machine.
#[test]
fn the_question_names_the_target_and_what_each_connector_keeps() {
    let ask = |sync: SyncInfo| {
        let mut a = app();
        a.sync = sync;
        ask(&mut a);
        one_line(&draw_at(&a, 100, 30))
    };
    let with = |name: &str, target: &str| SyncInfo {
        target: Some(target.into()),
        ..connected(name)
    };
    let dir = ask(with("dir", "/srv/tasqx-sync"));
    assert!(dir.contains("Target /srv/tasqx-sync"), "{dir}");
    assert!(
        dir.contains("the folder setting of the dir connector"),
        "{dir}"
    );
    assert!(
        !dir.contains("credential") && !dir.contains("keyring"),
        "{dir}"
    );

    let r2 = ask(with("r2", "bucket b, object key o, account a"));
    assert!(
        r2.contains("Target bucket b, object key o, account a"),
        "{r2}"
    );
    assert!(r2.contains("Secret Access Key in the OS keyring"), "{r2}");

    let other = ask(connected("harbor"));
    let says = "not known: the harbor connector does not tell tasqx";
    assert!(other.contains(says), "{other}");
    assert!(other.contains("can include a credential"), "{other}");
    let gone = ask(connected("dir"));
    assert!(
        gone.contains("the settings of dir cannot be read"),
        "{gone}"
    );
}

/// A passphrase file that is there and cannot be read is still one that is
/// removed, so the question warns of it; and the Sync line says it before
/// the date, where a narrow window keeps it.
#[test]
fn a_passphrase_that_cannot_be_read_is_said_and_still_warned_of() {
    let mut a = app();
    a.sync = SyncInfo {
        encrypted: false,
        key_file: true,
        problem: Some("tasks.db.sync.key: stream did not contain valid UTF-8".into()),
        synced_relative: Some("2d ago".into()),
        ..connected("dir")
    };
    let text = one_line(&draw_at(&a, 56, 16));
    assert!(text.contains("SYNC dir · passphrase unreadable"), "{text}");
    ask(&mut a);
    let text = one_line(&draw_at(&a, 80, 24));
    assert!(text.contains("open only with this passphrase"), "{text}");
    assert!(text.contains("and its saved passphrase"), "{text}");
}
