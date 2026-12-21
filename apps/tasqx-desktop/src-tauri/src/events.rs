//! What a connection tells the frontend: its lines, and its one close.

use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// Emitted per line the daemon sends, as `{ attempt, line }`.
const EVENT_LINE: &str = "tasqx://line";
/// Emitted exactly once when a connection ends, as `{ attempt, reason }`.
const EVENT_CLOSED: &str = "tasqx://closed";

/// Where a connection's lines and its one close go: the webview in the app,
/// a channel in the tests.
pub(crate) trait Sink: Send + 'static {
    fn line(&self, line: String);
    fn closed(&self, reason: String);
}

/// The webview, with every event tagged by the generation of the connection
/// it belongs to, which is the `attempt` `daemon_reserve` handed out. A
/// replaced connection's thread can still emit after the replacement is up
/// (an emit happens outside the lock), so the frontend keeps only the events
/// of the attempt it is waiting on.
#[derive(Clone)]
pub(crate) struct Webview {
    pub(crate) app: AppHandle,
    pub(crate) attempt: u64,
}

#[derive(Clone, Serialize)]
struct LineEvent {
    attempt: u64,
    line: String,
}

#[derive(Clone, Serialize)]
struct ClosedEvent {
    attempt: u64,
    reason: String,
}

impl Sink for Webview {
    fn line(&self, line: String) {
        let attempt = self.attempt;
        let _ = self.app.emit(EVENT_LINE, LineEvent { attempt, line });
    }
    fn closed(&self, reason: String) {
        let attempt = self.attempt;
        let _ = self.app.emit(EVENT_CLOSED, ClosedEvent { attempt, reason });
    }
}
