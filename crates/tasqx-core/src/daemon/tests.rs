//! Fixtures the tests of more than one daemon module use.

mod slow_origins;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::hub::Hub;
use super::lock_recover;
use super::shared::Shared;
use crate::engine::Engine;
use crate::log::{Deferring, Logger, StderrLogger};

pub(super) static CLIENT_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn client_test_socket(label: &str) -> String {
    let n = CLIENT_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    if cfg!(windows) {
        format!("tasqx-client-{label}-{}-{n}", std::process::id())
    } else {
        std::env::temp_dir()
            // Short: macOS allows 103 bytes for the whole path.
            .join(format!("{label}-{n}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// Run a client script on its own thread and fail the test rather than hang
/// if it blocks. Every shutdown assertion below is about a frame that either
/// arrives or is silently dropped, and a dropped frame parks the client in a
/// read that nothing will ever satisfy — without a deadline the regression
/// shows up as a wedged test run instead of a failed assertion.
pub(super) fn with_deadline<T: Send + 'static>(
    what: &str,
    script: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(script());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|_| panic!("{what}: the daemon never answered"))
}

pub(super) fn shared(engine: Engine) -> Shared {
    shared_logging_to(engine, Arc::new(StderrLogger))
}

/// [`shared`], logging through `logger` as `serve` does: behind
/// [`Deferring`].
pub(super) fn shared_logging_to(engine: Engine, logger: Arc<dyn Logger>) -> Shared {
    let logger: Arc<dyn Logger> = Arc::new(Deferring::new(logger));
    Shared {
        engine: Arc::new(Mutex::new(engine)),
        hub: Hub::new(logger.clone()),
        logger,
        shutdown: Arc::new(AtomicBool::new(false)),
        watermark: Arc::new(Mutex::new(0)),
        next_reminder: Arc::new(Mutex::new(None)),
        fatal: None,
        sync: None,
    }
}

pub(super) fn add_task(sh: &Shared, title: &str) -> i64 {
    let g = lock_recover(&sh.engine);
    g.task_add(&json!({ "title": title }))
        .unwrap()
        .get("short_id")
        .and_then(Value::as_i64)
        .unwrap()
}
