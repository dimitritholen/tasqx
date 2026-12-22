//! Task #178: `d` (disconnect) while a sync of the same store runs. The sync
//! runs on a thread of its own with its own handles, held in its push by the
//! folder remote's lock; the lock between them is the operating system's, so
//! a thread holds it as another process would.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::backend::Backend;
use crate::config_cmd::sync_section::{disconnect_sync, submit_sync_setup, sync_now, why_first};
use crate::config_cmd::tests::{sync_tui_scratch, ONE_SYNC};
use crate::sync;
use crate::theme::{self, Ctx};
use crate::tui::settings::tests::{app, draw_at, one_line};

fn backend(store: &Path) -> Backend {
    Backend::Local(tasqx_core::Engine::open(store.to_str().unwrap()).unwrap())
}

fn blobs(remote: &Path) -> usize {
    std::fs::read_dir(remote.join("snapshots")).map_or(0, Iterator::count)
}

/// Set up `store` on the folder `remote` and sync it once.
fn set_up_and_sync(store: &Path, remote: &Path) {
    let connector = sync::connector_at(store, "dir").unwrap();
    let values = tasqx_core::remote::Values::from([(
        "path".to_string(),
        remote.to_string_lossy().into_owned(),
    )]);
    sync::apply_setup(
        store,
        "dir",
        &connector,
        &[],
        values,
        "correct horse".into(),
    )
    .expect("set up");
    let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
    sync::run(&mut backend(store), &ctx).expect("sync once");
}

/// A sync of `store` on a thread of its own, held in its push by the folder
/// remote's lock until [`HeldSync::release`].
struct HeldSync {
    lock: std::path::PathBuf,
    thread: std::thread::JoinHandle<Result<(), tasqx_core::ApiError>>,
}

impl HeldSync {
    fn start(store: &Path, remote: &Path) -> HeldSync {
        let lock = remote.join("lock");
        std::fs::write(&lock, "").unwrap();
        let before = blobs(remote);
        let store = store.to_path_buf();
        let thread = std::thread::spawn(move || {
            let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
            sync::run(&mut backend(&store), &ctx).map(|_| ())
        });
        let started = Instant::now();
        while blobs(remote) == before {
            assert!(started.elapsed() < Duration::from_secs(30), "no push");
            std::thread::sleep(Duration::from_millis(20));
        }
        HeldSync { lock, thread }
    }

    /// Let the push go on, and insist the sync finished.
    fn release(self) {
        std::fs::remove_file(&self.lock).unwrap();
        self.thread.join().unwrap().expect("the sync finishes");
    }
}

#[test]
fn a_disconnect_while_a_sync_runs_is_refused_and_the_sync_leaves_both_files() {
    let _one = ONE_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = sync_tui_scratch("during-sync") else {
        return;
    };
    let (store, remote) = (dir.join("tasks.db"), dir.join("remote"));
    set_up_and_sync(&store, &remote);
    let mut be = backend(&store);
    be.call("task.add", &json!({ "title": "Water the plants" }))
        .unwrap();

    let syncing = HeldSync::start(&store, &remote);

    let refused = disconnect_sync(&mut be).expect_err("a sync is running");
    assert_eq!(refused.code, tasqx_core::ErrorCode::Conflict);
    assert!(
        refused.message.contains("nothing was disconnected"),
        "{}",
        refused.message
    );
    syncing.release();
    let files = |store: &Path| {
        let state = sync::state_path(store).exists();
        (state, sync::key_path(store).exists())
    };
    assert_eq!(files(&store), (true, true), "half a connection");

    disconnect_sync(&mut be).expect("nothing runs now");
    assert_eq!(files(&store), (false, false));
}

/// Review round 1: two stores in one directory share the connector's
/// settings (#229), so a setup of one while the other syncs is kept out by
/// the connector's lock, and the folder the sync uses does not move.
#[test]
fn a_setup_of_another_store_beside_a_running_sync_is_refused() {
    let _one = ONE_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = sync_tui_scratch("beside-sync") else {
        return;
    };
    let (store, remote) = (dir.join("tasks.db"), dir.join("remote"));
    set_up_and_sync(&store, &remote);
    backend(&store)
        .call("task.add", &json!({ "title": "Water the plants" }))
        .unwrap();
    let config = dir.join("remotes").join("dir").join("config.json");
    let before = std::fs::read(&config).unwrap();
    let syncing = HeldSync::start(&store, &remote);

    let other = dir.join("other.db");
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let values = tasqx_core::remote::Values::from([(
        "path".to_string(),
        elsewhere.to_string_lossy().into_owned(),
    )]);
    let connector = sync::connector_at(&other, "dir").unwrap();
    let e = sync::apply_setup(&other, "dir", &connector, &[], values, "pass".into())
        .expect_err("the connector's settings are in use");
    assert_eq!(e.code, tasqx_core::ErrorCode::Conflict, "{}", e.message);
    assert!(
        e.message.contains("shares the `dir` connector"),
        "{}",
        e.message
    );
    assert_eq!(std::fs::read(&config).unwrap(), before);
    syncing.release();
}

/// Task #220: `s` over two stores that each made a task 1 hands the screen
/// the renumbered one in `tasqx sync`'s own words, apart from the footer line.
#[test]
fn sync_now_hands_over_the_words_for_each_renumbered_task() {
    let _one = ONE_SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let Some(dir) = sync_tui_scratch("renumbered") else {
        return;
    };
    let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
    let remote = dir.join("remote").to_string_lossy().into_owned();
    let sync_one = |name: &str| {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        let mut be = backend(&dir.join(name).join("tasks.db"));
        be.call("project.create", &json!({"name": "home"})).unwrap();
        be.call("task.add", &json!({ "title": name })).unwrap();
        let values = [("path".to_string(), remote.clone())].into();
        submit_sync_setup(&mut be, "dir", values, &[], "correct horse".into()).expect("set up");
        sync_now(&mut be, &ctx).expect("sync now")
    };
    assert_eq!(sync_one("theirs").1, Vec::<String>::new());
    let (said, moved) = sync_one("ours");
    assert!(said.starts_with("synced   1 new task"), "{said}");
    assert_eq!(
        moved,
        ["renumbered: #1 is taken here, so task \"theirs\" is now #2"]
    );
}

/// Review round 2: the footer holds half a small window, and paths can be
/// long, so why the state file could not be written comes before any of them.
#[test]
fn a_cut_footer_still_says_why_the_numbers_could_not_be_kept() {
    let deep = "a-folder-with-a-long-name/".repeat(9);
    let state = std::path::PathBuf::from(format!("/home/me/{deep}tasks.db.sync.json"));
    let why = "Permission denied (os error 13)";
    let unwritten = format!("sync: cannot write {}: {why}", state.display());
    let pushed = format!("sync: another push holds /srv/{deep}lock; try again shortly");
    let lost = "What was merged gave 2 tasks another number here, which could not be kept";
    for message in [
        format!("{pushed}. {lost} for `tasqx sync --status` ({unwritten})"),
        format!("{unwritten}. {lost} for `tasqx sync --status`"),
        unwritten.clone(),
    ] {
        for (w, h) in [(80, 12), (40, 12)] {
            let mut screen = app();
            screen.sync_now_failed(why_first(&message, &state), Vec::new());
            let text = one_line(&draw_at(&screen, w, h));
            assert!(text.contains(why), "{w}x{h}: {text}");
        }
    }
    assert_eq!(why_first(&pushed, &state), pushed);
}
