//! `config edit`'s Sync section (#884) over a real store and the real `dir`
//! connector, through the screen's own loop.

use super::*;

/// The real `tasqx-remote-dir` connector, built beside `tasqx` in this
/// workspace's target directory. `None` when the workspace has not built
/// it — the tests below skip rather than fail, the same way a missing
/// fixture would, since a unit test (unlike an integration test) gets no
/// `CARGO_BIN_EXE_*` to find it by.
fn workspace_connector(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // A sibling package's binary sits in `<target>/<profile>/`. This test
    // binary is usually one level below, in `deps/`, but under a separate
    // build dir (cargo-llvm-cov's `build/tasqx-cli/<hash>/out/`) it sits
    // deeper, so the nearest ancestor holding the binary wins.
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

/// A `PATH` of this test's own, with `tasqx-remote-dir` on it under its
/// real name, ahead of whatever else is already there.
fn sync_tui_scratch(tag: &str) -> (PathBuf, std::ffi::OsString) {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-config-edit-sync-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let connector =
        workspace_connector("tasqx-remote-dir").expect("run `cargo test --workspace` first");
    let exe = format!("tasqx-remote-dir{}", std::env::consts::EXE_SUFFIX);
    // A link, not a copy: a copy is a write fd that a sibling test's forked
    // child can inherit, and exec'ing the copy meanwhile fails with ETXTBSY.
    #[cfg(unix)]
    std::os::unix::fs::symlink(&connector, bin.join(&exe)).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(&connector, bin.join(&exe)).unwrap();
    let mut dirs = vec![bin.clone()];
    dirs.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    (dir, std::env::join_paths(dirs).unwrap())
}

/// Held by a test that runs a sync: its work directory is named after the
/// process and the attempt, so two at once in one process share it. Only a
/// test ever has two.
static ONE_SYNC: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Submitting the connect form performs the SAME write `tasqx sync setup`
/// does: `<store>.sync.json` names the connector, `<store>.sync.key`
/// holds the passphrase at 0600, both byte-for-byte what the CLI path
/// would have written for the same inputs. Driven through the form's own
/// state machine (`on_key`) and `submit_sync_setup`, never through a real
/// terminal.
#[test]
fn the_form_submit_writes_the_same_state_and_key_file_as_sync_setup() {
    let _one = ONE_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let (dir, path_var) = sync_tui_scratch("submit");
    // `Connector::find` reads the real `PATH`; there is no injection
    // point for it, so this ADDS to the process' PATH rather than
    // replacing it (never removing what was already reachable) — the
    // same trade the module doc for `sync.rs`'s own integration suite
    // makes, there through a child process' env instead of this one.
    std::env::set_var("PATH", &path_var);

    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();

    let fields = describe_connector(&mut be, "dir").expect("describe dir");
    assert_eq!(fields.len(), 1, "dir asks for one field: path");
    let mut app = tui::settings::App::new(
        vec![build_row(
            config::find("theme.name").unwrap(),
            "nord".into(),
            "default".into(),
            &[],
        )],
        tui::settings::SyncInfo::default(),
    );
    app.sync_form_ready("dir".to_string(), fields);
    let press = |c| ratatui::crossterm::event::KeyEvent::new(c, KeyModifiers::NONE);
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    for c in remote.to_string_lossy().chars() {
        app.on_key(press(KeyCode::Char(c)));
    }
    app.on_key(press(KeyCode::Enter)); // path -> passphrase
    for c in "correct horse battery staple".chars() {
        app.on_key(press(KeyCode::Char(c)));
    }
    app.on_key(press(KeyCode::Enter)); // passphrase -> confirm
    for c in "correct horse battery staple".chars() {
        app.on_key(press(KeyCode::Char(c)));
    }
    let Some(tui::settings::Action::SyncSubmit {
        name,
        values,
        secret,
        passphrase,
    }) = app.on_key(press(KeyCode::Enter))
    else {
        panic!("the filled-in form must submit");
    };

    let info = submit_sync_setup(&mut be, &name, values, &secret, passphrase)
        .expect("the connector must accept an absolute path");
    assert_eq!(info.connector.as_deref(), Some("dir"));
    assert!(info.encrypted);

    // The same two files `tasqx sync setup` writes, and the same shape:
    // the connector's name, no version yet, and the key at 0600.
    let state: Value =
        serde_json::from_slice(&std::fs::read(sync::state_path(&store)).unwrap()).unwrap();
    assert_eq!(state["connector"], "dir");
    assert_eq!(state["version"], Value::Null);
    let key = std::fs::read_to_string(sync::key_path(&store)).unwrap();
    assert_eq!(key, "correct horse battery staple");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(sync::key_path(&store))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }

    // `s` on a colour terminal: the line the Sync section shows carries
    // no SGR escape, which ratatui would draw as text.
    let colour = Ctx::new(
        theme::load("nord", None),
        theme::Caps {
            depth: theme::ColorDepth::Truecolor,
            ansi: true,
            unicode: true,
        },
    );
    let line = sync_now_line(&mut be, &colour).expect("sync now");
    assert!(line.starts_with("synced"), "{line:?}");
    assert!(!line.contains('\x1b'), "{line:?}");
}

/// `d`, confirmed, removes both files and leaves the remote untouched —
/// there is nothing in the disconnect path that could reach it, since no
/// connector is even resolved.
#[test]
fn disconnect_removes_both_files_and_leaves_the_remote_untouched() {
    let (dir, path_var) = sync_tui_scratch("disconnect");
    std::env::set_var("PATH", &path_var);
    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();

    let connector = sync::connector_at(&store, "dir").unwrap();
    let values = tasqx_core::remote::Values::from([(
        "path".to_string(),
        remote.to_string_lossy().into_owned(),
    )]);
    sync::apply_setup(
        &store,
        "dir",
        &connector,
        &[],
        values,
        "correct horse battery staple".to_string(),
    )
    .expect("set up first");
    assert!(sync::state_path(&store).is_file());
    assert!(sync::key_path(&store).is_file());
    let before: Vec<_> = std::fs::read_dir(&remote).unwrap().collect();

    disconnect_sync(&mut be).expect("disconnect");
    assert!(!sync::state_path(&store).exists());
    assert!(!sync::key_path(&store).exists());
    let after: Vec<_> = std::fs::read_dir(&remote).unwrap().collect();
    assert_eq!(
        before.len(),
        after.len(),
        "the remote directory itself is untouched"
    );
}

/// Every file under `dir` with its bytes.
fn bytes_under(dir: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if e.is_dir() {
            out.extend(bytes_under(&e));
        } else {
            out.insert(e.clone(), std::fs::read(&e).unwrap());
        }
    }
    out
}

/// #78: the disconnect question against a real store and a real folder
/// remote, through the screen's own loop. Cancelled, not one byte of the
/// store's sync files, the connector's state or the remote changes.
/// Confirmed, exactly the two files the question names are gone, and what
/// it says stays is there: the remote's snapshots and the connector's own
/// settings.
#[test]
fn cancelling_a_disconnect_changes_nothing_and_confirming_removes_two_files() {
    use crate::tui::testing::Script;
    use ratatui::crossterm::event::KeyCode;
    let _one = ONE_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let (dir, path_var) = sync_tui_scratch("question");
    std::env::set_var("PATH", &path_var);
    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    let values = tasqx_core::remote::Values::from([(
        "path".to_string(),
        remote.to_string_lossy().into_owned(),
    )]);
    submit_sync_setup(&mut be, "dir", values, &[], "correct horse".into()).expect("set up");
    sync_now_line(&mut be, &ctx).expect("sync once, so the remote holds a snapshot");

    let watched = |dir: &std::path::Path| {
        let mut all = bytes_under(&dir.join("remote"));
        all.extend(bytes_under(&dir.join("remotes")));
        for path in [sync::state_path(&store), sync::key_path(&store)] {
            if let Ok(bytes) = std::fs::read(&path) {
                all.insert(path, bytes);
            }
        }
        all
    };
    let before = watched(&dir);
    let mut s = Screen {
        dir: dir.clone(),
        store: store.clone(),
        be,
        ctx,
    };
    let mut press = |answer: KeyCode| {
        let mut app = s.app();
        // Slower than what counts as typed ahead (D323).
        let input = Script::new()
            .ch('d')
            .key(PAUSE, answer)
            .key(PAUSE, KeyCode::Char('q'));
        s.run(&mut app, input).unwrap();
        app.sync.connector
    };
    for cancel in [KeyCode::Esc, KeyCode::Char('n'), KeyCode::Enter] {
        assert_eq!(press(cancel).as_deref(), Some("dir"), "{cancel:?}");
        assert_eq!(watched(&dir), before, "{cancel:?} changed something");
    }

    assert_eq!(press(KeyCode::Char('Y')), None);
    let mut left = before.clone();
    left.remove(&sync::state_path(&store))
        .expect("a state file");
    left.remove(&sync::key_path(&store)).expect("a key file");
    assert_eq!(
        watched(&dir),
        left,
        "it removed more, or less, than it says"
    );
    assert!(
        left.contains_key(&dir.join("remotes").join("dir").join("config.json")),
        "the connector's settings stay, as the question says"
    );
    assert!(left.keys().any(|p| p.starts_with(&remote)));
}

/// The settings screen over a store that syncs through `dir`, driven by a
/// script of events, with what the last run left. No connector is run: the
/// files are the ones `sync setup` writes.
struct Screen {
    dir: PathBuf,
    store: PathBuf,
    be: Backend,
    ctx: Ctx,
}

impl Screen {
    fn connected(tag: &str) -> Screen {
        let (dir, _) = sync_tui_scratch(tag);
        let store = dir.join("tasks.db");
        let be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
        std::fs::write(sync::state_path(&store), r#"{"connector":"dir"}"#).unwrap();
        std::fs::write(sync::key_path(&store), "correct horse").unwrap();
        let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
        Screen {
            dir,
            store,
            be,
            ctx,
        }
    }

    /// The state, the key: which of them is there.
    fn files(&self) -> (bool, bool) {
        (
            sync::state_path(&self.store).exists(),
            sync::key_path(&self.store).exists(),
        )
    }

    /// Run the screen on `input`, from `app` as it is.
    fn run(
        &mut self,
        app: &mut tui::settings::App,
        mut input: impl tui::Input,
    ) -> std::io::Result<Vec<(String, String)>> {
        let mut term = ratatui::Terminal::new(crate::tui::testing::Recording::new(80, 24)).unwrap();
        let (be, ctx) = (&mut self.be, &self.ctx);
        let caps = theme::Caps::PLAIN;
        crate::config_cmd::settings_loop(&mut term, &mut input, app, caps, None, be, ctx)
    }

    fn app(&mut self) -> tui::settings::App {
        tui::settings::App::new(
            vec![build_row(
                config::find("dashboard.enabled").unwrap(),
                "true".into(),
                "default".into(),
                &[],
            )],
            crate::config_cmd::sync_info(&mut self.be),
        )
    }
}

const PAUSE: std::time::Duration = std::time::Duration::from_secs(1);
const NOW: std::time::Duration = std::time::Duration::ZERO;

fn key_event(
    code: ratatui::crossterm::event::KeyCode,
    kind: ratatui::crossterm::event::KeyEventKind,
) -> ratatui::crossterm::event::Event {
    use ratatui::crossterm::event::{Event, KeyEvent, KeyModifiers};
    Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
}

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

/// Review round 1, major 4: a connector repeats a secret in its refusal,
/// and the refusal is shown on the form, printed and put in `--json`. The
/// real `dir` quotes its folder back, so its field is called a secret here.
#[test]
fn a_secret_a_connector_repeats_is_in_no_message() {
    let (dir, path_var) = sync_tui_scratch("repeats");
    std::env::set_var("PATH", &path_var);
    let store = dir.join("tasks.db");
    let connector = sync::connector_at(&store, "dir").unwrap();
    let refuse = |secret: &[String]| {
        let typed = "hunter2/relative".to_string();
        let values = tasqx_core::remote::Values::from([("path".to_string(), typed)]);
        let pass = "correct horse".to_string();
        sync::apply_setup(&store, "dir", &connector, secret, values, pass)
            .expect_err("not an absolute path")
    };
    assert!(
        refuse(&[]).message.contains("hunter2/relative"),
        "dir no longer repeats it, so this proves nothing"
    );
    let e = refuse(&["path".to_string()]);
    assert_eq!(e.code, tasqx_core::ErrorCode::BadRequest);
    assert!(!e.message.contains("hunter2"), "{}", e.message);
    assert!(
        e.message.contains("is not an absolute path"),
        "{}",
        e.message
    );
    assert!(!sync::state_path(&store).exists());
}

/// Review round 1, major 1: the target is read from the connector's own
/// settings, for the two that tasqx ships, and only the fields that say
/// where. Whatever else is in the file is not shown, nor is another
/// connector's file read.
#[test]
fn the_sync_target_is_the_folder_or_the_bucket_and_never_a_secret() {
    let mut s = Screen::connected("target");
    let mut target = |name: &str, config: &str| {
        let at = s.dir.join("remotes").join(name);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("config.json"), config).unwrap();
        let state = json!({ "connector": name }).to_string();
        std::fs::write(sync::state_path(&s.store), state).unwrap();
        crate::config_cmd::sync_info(&mut s.be).target
    };
    let dir = target("dir", r#"{"path":"/srv/sync\u001b[2J","token":"hunter2"}"#);
    let dir = dir.expect("a folder");
    assert!(
        dir.starts_with("/srv/sync") && !dir.contains('\x1b'),
        "{dir:?}"
    );
    let r2 = r#"{"account_id":"acc","bucket":"b","object_key":"o",
        "access_key_id":"AKIA","secret_access_key":"hunter2"}"#;
    let said = target("r2", r2).expect("a bucket");
    assert_eq!(said, "bucket b, object key o, account acc");
    assert_eq!(target("harbor", r#"{"path":"hunter2"}"#), None);
    assert_eq!(target("dir", "{"), None);
}

/// Review round 1, major 6: `broken` was previewed as another theme and
/// saved. Its reason is known before it is drawn, and no way of saving it
/// takes it.
#[test]
fn a_theme_file_that_does_not_parse_has_a_problem_and_a_good_one_has_none() {
    let (dir, _) = sync_tui_scratch("themes");
    let write = |name: &str, text: &str| {
        std::fs::write(dir.join(format!("{name}.toml")), text).unwrap();
    };
    write("broken", "[roles\nheader = \n");
    write("fine", "[roles]\nheader = \"bold\"\n");
    // One read and one parse give the reason and the theme, and an unchanged
    // file is not parsed again however often the list is drawn.
    let loads = std::cell::Cell::new(0);
    let mut candidate = None;
    let mut problem = |name: &str| {
        let theme = frame_theme(&mut candidate, name, Some(&dir), |name, file| {
            loads.set(loads.get() + 1);
            theme::load_file(name, file)
        });
        theme_problem(name, theme, Some(&dir))
    };
    let why = problem("broken").expect("refused");
    assert!(!why.contains('\n') && !why.contains(" | "), "{why:?}");
    assert!(why.len() > 10, "it gives no reason: {why:?}");
    assert_eq!((problem("broken"), loads.get()), (Some(why), 1));
    assert_eq!(problem("fine"), None);
    assert_eq!(problem("nord"), None);
    assert!(problem("gone").is_some());
}

/// D323: a sync state file that is there and cannot be read is a problem
/// with its reason, never a store that was not set up.
#[test]
fn a_broken_sync_state_is_reported_and_not_read_as_not_set_up() {
    let (dir, _) = sync_tui_scratch("broken");
    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    assert_eq!(
        crate::config_cmd::sync_info(&mut be),
        tui::settings::SyncInfo::default()
    );
    std::fs::write(sync::state_path(&store), "{").unwrap();
    let why = crate::config_cmd::sync_info(&mut be)
        .problem
        .expect("a reason");
    assert!(why.contains("not a valid sync state"), "{why}");
}
