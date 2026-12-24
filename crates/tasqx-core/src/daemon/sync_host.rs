//! What a daemon asks of who can sync its store (D379). This crate knows the
//! connectors, not how a store syncs through one: the `tasqx` program does.

use serde_json::{json, Value};

use super::hub::Hub;
use crate::error::ApiError;

/// Answers `sync.status`, `sync.start` and `sync.automatic`. All are called on the thread of the
/// client that asks and never with the engine taken, so they may read files, but
/// none may wait for a sync or ask the network.
pub trait SyncHost: Send + Sync {
    /// The answer to `sync.status`.
    fn status(&self) -> Result<Value, ApiError>;

    /// The answer to `sync.start`: a sync runs from here on, or why none does.
    fn start(&self) -> Result<Value, ApiError>;

    /// The answer to `sync.automatic` (D380): automatic sync is on or off from
    /// here on, and how it stands then.
    fn set_automatic(&self, on: bool) -> Result<Value, ApiError>;

    /// `tell` gives each client that asked for it what changed about the syncs
    /// of this daemon. Called once, before the first client is there.
    fn tells(&self, tell: Box<dyn Fn(Value) + Send + Sync>);
}

/// Send what `host` tells to who subscribed with `sync`.
pub(super) fn connect(host: &dyn SyncHost, hub: &Hub) {
    let hub = hub.clone();
    host.tells(Box::new(move |data| {
        let told = json!({
            "tasqx": crate::API_VERSION,
            "event": "sync.changed",
            "data": data,
        });
        hub.broadcast_sync(&format!("{told}\n"));
    }));
}

#[cfg(test)]
pub(super) mod tests;
