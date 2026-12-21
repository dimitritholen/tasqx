//! Keys and pastes: which ones the screen answers, and which it drops.

use crate::config_cmd::sync_section::disconnect_sync;
use crate::config_cmd::tests::{key_event, sync_tui_scratch, Screen, NOW, PAUSE};
use crate::{sync, tui};

/// Review round 1, blocker 1: `dY` typed ahead opened the question and
/// answered it. What was typed before the question stood there is dropped,
/// however much of it there is; the answer after it counts.
#[test]
fn a_disconnect_is_not_answered_by_keys_typed_before_the_question() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    let mut s = Screen::connected("typed-ahead");
    let mut app = s.app();
    let script = Script::new().ch('d').ch('Y').ch('y').ch('y');
    s.run(
        &mut app,
        script
            .key(PAUSE, KeyCode::Esc)
            .key(PAUSE, KeyCode::Char('q')),
    )
    .unwrap();
    assert_eq!(s.files(), (true, true), "typed-ahead keys disconnected");
    assert_eq!(app.sync.connector.as_deref(), Some("dir"));

    let mut app = s.app();
    let script = Script::new().ch('d').ch('n').key(PAUSE, KeyCode::Char('Y'));
    s.run(&mut app, script.key(PAUSE, KeyCode::Char('q')))
        .unwrap();
    assert_eq!(s.files(), (false, false), "a fresh answer counts");
}

/// The same while the screen waits for another program: `dY` pressed at
/// `syncing…` is pressed at nothing. Ctrl-C among it still leaves.
#[test]
fn keys_pressed_while_the_screen_is_busy_are_dropped() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let mut s = Screen::connected("busy");
    // A connector that is not there: the sync fails at once, which is all
    // the waiting this needs.
    std::fs::write(sync::state_path(&s.store), r#"{"connector":"nowhere"}"#).unwrap();
    let mut app = s.app();
    let script = Script::new().ch('s').ch('d').ch('Y').ch('q');
    s.run(&mut app, script.key(PAUSE, KeyCode::Char('q')))
        .unwrap();
    assert_eq!(s.files(), (true, true));
    assert!(!app.is_asking(), "the d typed meanwhile was taken");

    let ctrl_c = Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    let mut app = s.app();
    let script = Script::new().ch('s').ch('d').event(NOW, ctrl_c);
    // Only a resize after it: a loop that did not leave runs out of script.
    let script = script.event(PAUSE, Event::Resize(80, 24));
    s.run(&mut app, script).expect("ctrl-c must leave");
}

/// A held key repeats as one press after another on Windows. Holding `d`
/// asks once and does not cancel its own question; holding Enter flips a
/// setting once. The same key pressed again after its release counts.
#[test]
fn a_held_key_acts_once() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    use ratatui::crossterm::event::KeyEventKind::{Press, Release};
    let mut s = Screen::connected("held");
    let mut app = s.app();
    let tap = |script: Script, code| {
        script
            .event(PAUSE, key_event(code, Press))
            .event(PAUSE, key_event(code, Release))
    };
    let mut script = tap(Script::new(), KeyCode::Down);
    // An even number: were each one taken, the last would close it.
    for _ in 0..4 {
        script = script.event(PAUSE, key_event(KeyCode::Char('d'), Press));
    }
    // Still open, or `y` would do nothing.
    script = tap(script, KeyCode::Char('y'));
    s.run(&mut app, tap(script, KeyCode::Char('q'))).unwrap();
    assert_eq!(s.files(), (false, false), "the held d closed its question");
}

/// Review round 2, blocker: a `y` that was down before the question stood
/// there repeats into it. It is no answer until it was let go, on the three
/// kinds of terminal there are (D320): one that reports releases, one that
/// makes a release up right behind every press, and one that reports none.
#[test]
fn a_y_held_since_before_the_question_is_no_answer() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    use ratatui::crossterm::event::KeyEventKind::{Press, Release};
    let ms = std::time::Duration::from_millis;
    let y = KeyCode::Char('y');
    let mut s = Screen::connected("held-y");
    let mut run = |windows: bool, made_up: bool, after: &[(u64, bool)]| {
        let mut app = s.app();
        let mut script = Script::new();
        script.windows_console = windows;
        let press = |script: Script, wait, code| {
            let script = script.event(wait, key_event(code, Press));
            if made_up {
                script.event(NOW, key_event(code, Release))
            } else {
                script
            }
        };
        script = press(script, NOW, KeyCode::Char('d'));
        for wait in [0, 650, 33, 500, 33] {
            script = press(script, ms(wait), y);
        }
        for &(wait, down) in after {
            script = script.event(ms(wait), key_event(y, if down { Press } else { Release }));
        }
        // Left by the end of the script, so what the last key did stands.
        s.run(&mut app, script).expect_err("the screen closed");
        let told = app.status.contains("let go of y");
        assert_eq!(told, app.is_asking(), "{}", app.status);
        (app.is_asking(), s.files())
    };
    let kept = (true, (true, true));
    assert_eq!(run(true, false, &[]), kept, "held, on Windows");
    assert_eq!(run(true, false, &[(2000, true)]), kept, "a slow repeat");
    assert_eq!(run(true, true, &[]), kept, "held, with releases made up");
    assert_eq!(run(false, false, &[]), kept, "held, with no releases");
    // Let go and pressed again it counts.
    let gone = (false, (false, false));
    assert_eq!(run(true, false, &[(60, false), (80, true)]), gone);
}

/// The same `y` where nothing tells that it was let go: a pause does (D320).
#[test]
fn a_y_pressed_again_after_a_pause_is_an_answer_without_releases() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    let mut s = Screen::connected("paused-y");
    let mut app = s.app();
    let script = Script::new().ch('d').ch('y');
    let script = script.key(PAUSE * 2, KeyCode::Char('y'));
    s.run(&mut app, script).expect_err("the screen closed");
    assert_eq!(s.files(), (false, false));
}

/// Review round 2, major 1: the second file is the one that cannot go. What
/// is said to be left is what is left, and once the file can be read again
/// `d` finishes it in the same screen, which had kept the old error.
#[test]
fn a_disconnect_that_fails_on_the_second_file_is_finished_by_d() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    let mut s = Screen::connected("second-file");
    let state = sync::state_path(&s.store);
    let mut app = s.app();
    s.run(&mut app, Script::new().ch('d')).unwrap_err();
    assert!(app.is_asking());
    // Neither read nor removed as a file, as under another program's lock.
    std::fs::remove_file(&state).unwrap();
    std::fs::create_dir(&state).unwrap();
    s.run(&mut app, Script::new().key(PAUSE, KeyCode::Char('y')))
        .unwrap_err();
    assert_eq!(s.files(), (true, false), "the passphrase goes first");
    let said = app.status.clone();
    assert!(said.contains("sync record is still there"), "{said}");
    // Still locked: `d` says so and asks nothing.
    s.run(&mut app, Script::new().ch('d')).unwrap_err();
    assert!(!app.is_asking());

    std::fs::remove_dir(&state).unwrap();
    std::fs::write(&state, r#"{"connector":"dir"}"#).unwrap();
    let again = Script::new().ch('d').key(PAUSE, KeyCode::Char('y'));
    s.run(&mut app, again).unwrap_err();
    assert_eq!(s.files(), (false, false), "{}", app.status);
}

/// Review round 2, major 2: what is secret is what the form that took it said
/// is, whatever the connector says when it is asked again. The real `dir`
/// calls its folder public and quotes it back.
#[test]
fn a_field_the_form_hid_stays_hidden_in_the_refusal() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let mut s = Screen::connected("form-secret");
    let (_, path_var) = sync_tui_scratch("form-secret-path");
    std::env::set_var("PATH", path_var);
    let mut app = s.app();
    let field = tasqx_core::remote::Field {
        key: "path".into(),
        label: "Token".into(),
        secret: true,
        help: String::new(),
        help_url: None,
    };
    app.sync_form_ready("dir".into(), vec![field]);
    for text in ["hunter2/relative\n", "correct horse\n", "correct horse"] {
        for c in text.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                c => KeyCode::Char(c),
            };
            app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        }
    }
    s.run(&mut app, Script::new().key(NOW, KeyCode::Enter))
        .unwrap_err();
    let tui::settings::Mode::SyncForm(form) = &app.mode else {
        panic!("left the form")
    };
    let error = form.error.as_deref().expect("a relative path is refused");
    assert!(error.contains("is not an absolute path"), "{error}");
    assert!(!format!("{form:?}").contains("hunter2"), "{form:?}");
}

/// Review round 1, major 5. Where a paste comes as key presses, its line
/// break is told from Enter by its speed: the text is refused whole, and
/// the focus stays. A paste event goes into the field.
#[test]
fn a_paste_never_moves_or_submits_the_form() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let mut s = Screen::connected("paste");
    let field = |key: &str| tasqx_core::remote::Field {
        key: key.into(),
        label: key.into(),
        secret: false,
        help: String::new(),
        help_url: None,
    };
    let ctrl_c = Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    let mut typed = |mut script: Script, as_keys: bool| {
        let mut app = s.app();
        app.sync_form_ready("dir".into(), vec![field("a"), field("b")]);
        script.windows_console = as_keys;
        s.run(&mut app, script.event(PAUSE, ctrl_c.clone()))
            .unwrap();
        let tui::settings::Mode::SyncForm(form) = &app.mode else {
            panic!("left the form: {:?}", app.mode)
        };
        let values: Vec<String> = form.fields.iter().map(|f| f.value.clone()).collect();
        (values.join("|"), form.cursor, form.error.is_some())
    };
    let keys = |text: &str| {
        text.chars().fold(Script::new(), |s, c| match c {
            '\n' => s.key(NOW, KeyCode::Enter),
            '\t' => s.key(NOW, KeyCode::Tab),
            c => s.ch(c),
        })
    };
    assert_eq!(typed(keys("one\ntwo\n"), true), ("|".into(), 0, true));
    assert_eq!(typed(keys("one\ttwo"), true), ("|".into(), 0, true));
    assert_eq!(typed(keys("/srv/q"), true), ("/srv/q|".into(), 0, false));
    // Typed at a person's speed, or alone, they are the keys they are.
    let slow = Script::new().ch('x').key(PAUSE, KeyCode::Tab);
    let slow = slow.key(PAUSE, KeyCode::Char('y'));
    assert_eq!(typed(slow, true), ("x|y".into(), 1, false));
    let event = |text: &str| Script::new().event(NOW, Event::Paste(text.into()));
    assert_eq!(
        typed(event("q\u{e9}yd"), false),
        ("q\u{e9}yd|".into(), 0, false)
    );
    assert_eq!(typed(event("one\ntwo"), false), ("|".into(), 0, true));
}

/// The same keys on a machine that stalls: they waited together, so they
/// are read together, and are typed all the same. Seen in the captures of
/// this screen: a backspace and the letter after it were lost.
#[test]
fn keys_typed_while_the_screen_stalled_are_not_a_paste() {
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    /// Every event is there already; each look at the clock is 100 ms on.
    struct Stalled(std::collections::VecDeque<Event>, std::cell::Cell<u32>);
    impl tui::Input for Stalled {
        fn next(&mut self, _: Option<std::time::Duration>) -> std::io::Result<Option<Event>> {
            Ok(self.0.pop_front())
        }
        fn now(&self) -> std::time::Instant {
            static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
            self.1.set(self.1.get() + 1);
            *START.get_or_init(std::time::Instant::now)
                + std::time::Duration::from_millis(100) * self.1.get()
        }
        fn windows_console(&self) -> bool {
            true
        }
    }
    let mut s = Screen::connected("stalled");
    let mut app = s.app();
    app.sync_form_ready("dir".into(), Vec::new());
    let codes = [
        KeyCode::Char('a'),
        KeyCode::Backspace,
        KeyCode::Char('C'),
        KeyCode::Tab,
        KeyCode::Char('d'),
    ];
    let mut events: std::collections::VecDeque<Event> = codes
        .map(|c| Event::Key(KeyEvent::new(c, KeyModifiers::NONE)))
        .into();
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    events.push_back(Event::Key(ctrl_c));
    s.run(&mut app, Stalled(events, std::cell::Cell::new(0)))
        .unwrap();
    let tui::settings::Mode::SyncForm(form) = &app.mode else {
        panic!("left the form")
    };
    assert_eq!((&*form.passphrase, &*form.passphrase_again), ("C", "d"));
}

/// Review round 1, major 2: with the passphrase locked, the state file was
/// already gone, and the key was left where nothing named it. The key goes
/// first now, so a refusal leaves the connection as it was; a key that is
/// left over anyway is reported and `d` removes it.
#[test]
fn a_disconnect_that_fails_stays_visible_and_can_be_finished() {
    let mut s = Screen::connected("locked");
    let key = sync::key_path(&s.store);
    // A directory in its place cannot be removed as a file, on any system.
    std::fs::remove_file(&key).unwrap();
    std::fs::create_dir(&key).unwrap();
    disconnect_sync(&mut s.be).expect_err("the key cannot be removed");
    assert_eq!(s.files(), (true, true), "half a disconnect");
    std::fs::remove_dir(&key).unwrap();

    std::fs::write(&key, "correct horse").unwrap();
    std::fs::remove_file(sync::state_path(&s.store)).unwrap();
    let info = crate::config_cmd::sync_info(&mut s.be);
    assert!(info.key_file && info.connector.is_none(), "{info:?}");
    disconnect_sync(&mut s.be).expect("finish it");
    assert_eq!(s.files(), (false, false));
    assert_eq!(
        crate::config_cmd::sync_info(&mut s.be),
        tui::settings::SyncInfo::default()
    );
}
