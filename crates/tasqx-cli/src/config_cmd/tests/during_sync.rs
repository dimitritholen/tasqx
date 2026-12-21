//! Task #178: `d` (disconnect) while a sync of the same store runs. The sync
//! runs on a thread of its own with its own handles, held in its push by the
//! folder remote's lock; the lock between them is the operating system's, so
//! a thread holds it as another process would.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::backend::Backend;
use crate::config_cmd::sync_section::disconnect_sync;
use crate::config_cmd::tests::{sync_tui_scratch, ONE_SYNC};
use crate::sync;
use crate::theme::{self, Ctx};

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

    std::fs::write(remote.join("lock"), "").unwrap();
    let before = blobs(&remote);
    let syncing = std::thread::spawn({
        let store = store.clone();
        move || {
            let ctx = Ctx::new(theme::load("nord", None), theme::Caps::PLAIN);
            sync::run(&mut backend(&store), &ctx).map(|_| ())
        }
    });
    let started = Instant::now();
    while blobs(&remote) == before {
        assert!(started.elapsed() < Duration::from_secs(30), "no push");
        std::thread::sleep(Duration::from_millis(20));
    }

    let refused = disconnect_sync(&mut be).expect_err("a sync is running");
    assert_eq!(refused.code, tasqx_core::ErrorCode::Conflict);
    assert!(
        refused.message.contains("nothing was disconnected"),
        "{}",
        refused.message
    );
    std::fs::remove_file(remote.join("lock")).unwrap();
    syncing.join().unwrap().expect("the sync finishes");
    let files = |store: &Path| {
        let state = sync::state_path(store).exists();
        (state, sync::key_path(store).exists())
    };
    assert_eq!(files(&store), (true, true), "half a connection");

    disconnect_sync(&mut be).expect("nothing runs now");
    assert_eq!(files(&store), (false, false));
}
