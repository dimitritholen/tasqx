//! What a caller can switch on in a daemon, and the defaults.

use std::sync::Arc;
use std::time::Duration;

use super::sync_host::SyncHost;
use crate::log::{Logger, StderrLogger};
use crate::notify::{LogNotifier, Notifier};

/// Optional daemon behaviours bundled into one struct so the entry point keeps a
/// stable arity as features are added (#17 token attribution, #18 OTLP): the
/// alternative — a positional argument or yet another `serve_with_*` variant per
/// feature — is exactly the churn this avoids.
pub struct DaemonOptions {
    /// Reminder notification transport (§9). Defaults to the always-safe log
    /// backend so tests and CI never grow an OS-notification dependency.
    pub notifier: Arc<dyn Notifier>,
    /// Diagnostic log sink for the daemon and its OTLP receiver. Defaults to
    /// [`StderrLogger`].
    ///
    /// The daemon never calls it while holding one of its locks (D281): a
    /// line logged under the engine, subscriber or watermark mutex is held and
    /// delivered on the same thread once they are released. It IS called on
    /// the thread that logged, though, and that includes the accept loop: the
    /// startup banner, a refused connection, the idle exit, and the gap
    /// recovery line `subscriber N resumed after dropping M event(s)`, which
    /// the accept loop logs on every tick. A sink must return without waiting
    /// on this daemon; one that queries it back from such a line waits on a
    /// loop that is waiting on it. A panic in the sink is contained. Lines
    /// from one thread arrive in the order they were logged; lines from
    /// different threads are not ordered against each other.
    pub logger: Arc<dyn Logger>,
    /// Spawn the async token-attribution thread (#17). Off by default
    /// (DESIGN §10): the daemon parses AI tool transcripts only when the user
    /// opts in via `[tokens] enabled`.
    pub tokens_enabled: bool,
    /// Run the local OTLP/HTTP receiver on `127.0.0.1:<port>` (#18). `None`
    /// (default) means no listener thread — the receiver is opt-in via
    /// `[otlp] enabled`, off by default (DESIGN §10).
    pub otlp_port: Option<u16>,
    /// Exit on our own after this long with no clients and no work (D5).
    ///
    /// `None` — the default — never exits. D5's 15 minutes is the default for
    /// the daemon a socket-requiring client *auto-spawns*, and nothing in this
    /// tree auto-spawns one yet: every daemon that exists today was started by
    /// a human typing `tasqx daemon`, and a process that walks away from a
    /// terminal its operator is watching is a bug, not a feature. So the
    /// default here is off and the CLI arms it from `[daemon] idle_timeout`;
    /// the auto-spawn half of D5, when it lands, passes the 15 minutes
    /// explicitly at the spawn site that knows it is a lazily-started daemon.
    pub idle_timeout: Option<Duration>,
    /// Where to record an idle-timeout retirement (D74). `None` — the default —
    /// records nothing.
    ///
    /// The idle timeout changes what an unchanged command line means: the
    /// moment the daemon leaves, the same `tasqx add` stops addressing the
    /// daemon's store and starts addressing `$TASQX_DB`'s — measured in the
    /// 2026-08-31 field test as two stores each holding a task `#1` from one
    /// command run twice, sixty seconds apart. The CLI passes the marker path
    /// it will look for on its next failed connect, so the first command after
    /// the transition can report it instead of switching silently. Written by
    /// the **idle branch alone**: a Ctrl-C is the operator's own act and
    /// leaves no note.
    pub retired_marker: Option<std::path::PathBuf>,
    /// Who answers `sync.status`, `sync.start` and `sync.automatic` (D379, D380). `None`, the default,
    /// refuses both with where they are answered.
    pub sync: Option<Arc<dyn SyncHost>>,
}

impl Default for DaemonOptions {
    fn default() -> Self {
        DaemonOptions {
            notifier: Arc::new(LogNotifier),
            logger: Arc::new(StderrLogger),
            tokens_enabled: false,
            otlp_port: None,
            idle_timeout: None,
            retired_marker: None,
            sync: None,
        }
    }
}

#[cfg(test)]
mod tests;
