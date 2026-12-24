//! `config edit`'s Sync section (#884) over a real store and the real `dir`
//! connector, through the screen's own loop.

mod during_sync;
mod keys;

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::backend::Backend;
use crate::config_cmd::edit::{build_row, frame_theme};
use crate::config_cmd::sync_section::{
    describe_connector, disconnect_sync, submit_sync_setup, sync_now,
};
use crate::config_cmd::values::theme_problem;
use crate::theme::Ctx;
use crate::{config, sync, theme, tui};

/// The real `tasqx-remote-dir` connector, built beside `tasqx` in this
/// workspace's target directory. `None` when the workspace has not built
/// it — the tests below skip rather than fail, the same way a missing
/// fixture would, since a unit test (unlike an integration test) gets no
/// `CARGO_BIN_EXE_*` to find it by.
pub(crate) fn workspace_connector(name: &str) -> Option<PathBuf> {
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

/// A fresh directory of this test's own, for a test that runs no connector.
fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tasqx-config-edit-sync-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// [`scratch_dir`] with an empty `remote` folder in it, and
/// `tasqx-remote-dir` put on the process' `PATH` under its real name, ahead of
/// whatever else is already there. `None`, with the reason printed, when the
/// workspace has not built the connector: the test that asked then skips.
///
/// `Connector::find` reads the real `PATH`; there is no injection point for
/// it, so this ADDS to the process' PATH rather than replacing it (never
/// removing what was already reachable) — the same trade the module doc for
/// `sync.rs`'s own integration suite makes, there through a child process' env
/// instead of this one.
fn sync_tui_scratch(tag: &str) -> Option<PathBuf> {
    let Some(connector) = workspace_connector("tasqx-remote-dir") else {
        eprintln!(
            "skipped: tasqx-remote-dir is not built in this target directory; \
             `cargo build -p tasqx-remote-dir` (or `cargo test --workspace`) builds it"
        );
        return None;
    };
    let dir = scratch_dir(tag);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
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
    std::env::set_var("PATH", std::env::join_paths(dirs).unwrap());
    std::fs::create_dir_all(dir.join("remote")).unwrap();
    Some(dir)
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
    let Some(dir) = sync_tui_scratch("submit") else {
        return;
    };

    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let remote = dir.join("remote");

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
    assert_eq!(state["own_connector"], "dir");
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
    let (line, _) = sync_now(&mut be, &colour).expect("sync now");
    assert!(line.starts_with("synced"), "{line:?}");
    assert!(!line.contains('\x1b'), "{line:?}");
}

/// `d`, confirmed, removes both files and leaves the remote untouched —
/// there is nothing in the disconnect path that could reach it, since no
/// connector is even resolved.
#[test]
fn disconnect_removes_both_files_and_leaves_the_remote_untouched() {
    let Some(dir) = sync_tui_scratch("disconnect") else {
        return;
    };
    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let remote = dir.join("remote");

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

/// D374, review round 1: a store that is alone leaves an id too, for one that
/// is moved in later.
#[test]
fn a_disconnect_leaves_an_id_with_the_settings_that_stores_shared() {
    for connector in ["dir", "own"] {
        let dir = scratch_dir(&format!("left-{connector}"));
        let store = dir.join("tasks.db");
        let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
        let shared = dir.join("remotes").join(connector);
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("config.json"), r#"{"path":"/b"}"#).unwrap();
        let state = json!({ "connector": connector }).to_string();
        std::fs::write(sync::state_path(&store), state).unwrap();
        disconnect_sync(&mut be).expect("disconnect");
        assert!(!sync::state_path(&store).exists());
        assert!(shared.with_extension("setup").is_file(), "{connector}");
    }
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
    let Some(dir) = sync_tui_scratch("question") else {
        return;
    };
    let store = dir.join("tasks.db");
    let mut be = Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap());
    let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
    let remote = dir.join("remote");
    let values = tasqx_core::remote::Values::from([(
        "path".to_string(),
        remote.to_string_lossy().into_owned(),
    )]);
    submit_sync_setup(&mut be, "dir", values, &[], "correct horse".into()).expect("set up");
    sync_now(&mut be, &ctx).expect("sync once, so the remote holds a snapshot");

    let watched = |dir: &std::path::Path| {
        let mut all = bytes_under(&dir.join("remote"));
        all.extend(bytes_under(&dir.join("tasks.db.sync.remotes")));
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
        left.contains_key(&dir.join("tasks.db.sync.remotes/dir/config.json")),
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
        let dir = scratch_dir(tag);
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

/// Review round 1, major 4: a connector repeats a secret in its refusal,
/// and the refusal is shown on the form, printed and put in `--json`. The
/// real `dir` quotes its folder back, so its field is called a secret here.
#[test]
fn a_secret_a_connector_repeats_is_in_no_message() {
    let Some(dir) = sync_tui_scratch("repeats") else {
        return;
    };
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
        let at = s.dir.join("tasks.db.sync.remotes").join(name);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("config.json"), config).unwrap();
        std::fs::write(at.with_extension("setup"), "an id").unwrap();
        let state = json!({ "own_connector": name, "setup": "an id" }).to_string();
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
    let dir = scratch_dir("themes");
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
    let dir = scratch_dir("broken");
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
