//! When an idle daemon leaves (DESIGN.md §12-D5), and the note it leaves behind (D74).

use std::time::{Duration, Instant};

use crate::log::Logger;

/// Record an idle-timeout retirement where `DaemonOptions::retired_marker`
/// said to (D74).
///
/// The body is self-describing prose plus three parseable lines — `socket`,
/// `store` (`-` for an in-memory engine, which no CLI daemon runs on), and
/// `retired` — because the file lives beside `config.toml` and somebody will
/// open it. A failed write is reported on stderr rather than swallowed: the
/// marker exists so a silent transition gets a voice, and losing it silently
/// would be the same defect one layer down.
pub(super) fn record_idle_retirement(
    marker: &std::path::Path,
    socket: &str,
    store: Option<&str>,
    logger: &dyn Logger,
) {
    let body = format!(
        "# tasqx wrote this when the daemon below left on its idle timeout (DESIGN.md D74).\n\
         # The next command that fails to reach it reports the retirement and deletes this file.\n\
         socket {socket}\n\
         store {}\n\
         retired {}\n",
        store.unwrap_or("-"),
        crate::clock::now(),
    );
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = std::fs::write(marker, body) {
        logger.log(
            "daemon",
            &format!(
                "could not record the idle retirement at {}: {e}",
                marker.display()
            ),
        );
    }
}

/// Whether the daemon has anything to be here for right now.
///
/// Every argument is a reason to stay, and each one is here because leaving
/// while it holds loses something the client cannot see:
///
///  * `clients` — a connection is admitted, so a request may be in flight or
///    about to be. This is the permit count, so it also covers the reader that
///    has read a frame but not answered it yet.
///  * `subscribers` — someone is watching the push stream. `watch` on a pipe
///    emits one line per event and never resyncs (see `OUT_QUEUE_CAP`), so a
///    daemon that leaves takes the rest of that stream with it and the consumer
///    reads silence, not an error. Implied by `clients` as the code stands;
///    asked separately because it is the property that matters, not the
///    implication.
///  * `reminder_due` — a reminder is close enough that we would have delivered
///    it. It is not lost outright (`ReminderScheduler`'s dedupe fires a
///    ripened-while-down reminder on the next start), but nothing restarts this
///    daemon on its own yet, so "late" here means "when a human next runs
///    `tasqx daemon`", which for a reminder is the same as never.
///  * `telemetry_recent` — an OTLP client (#18) has posted during this quiet
///    stretch. Those clients are AI tools posting over TCP: they hold no socket
///    connection and no subscription, so nothing else in this function can see
///    them, and a daemon that exits mid-export drops it with no error anywhere.
///    This is *traffic*, not *configuration*. An open-but-silent port is not a
///    reason to stay — see [`telemetry_since_idle_began`] for what happened
///    when it was.
///
/// Deliberately NOT a reason: the token-attribution thread (#17). It rebuilds
/// its pending set from the store on the tick after any daemon starts, so work
/// missed while down is picked up in full — its own doc comment states that,
/// and `attribution_tick` is what keeps it true.
pub(super) fn server_busy(
    clients: usize,
    subscribers: usize,
    reminder_due: bool,
    telemetry_recent: bool,
) -> bool {
    clients > 0 || subscribers > 0 || reminder_due || telemetry_recent
}

/// Whether an OTLP export landed after the current idle stretch began.
///
/// This exists because the first cut of D5 passed `otlp_port.is_some()` here.
/// That is a constant for the lifetime of the process, so `[otlp] enabled =
/// true` made `server_busy` answer true on every single accept iteration: the
/// idle clock could never start, `idle_shutdown_due` could never fire, and a
/// daemon started with both `[daemon] idle_timeout` and `[otlp] enabled` ran
/// forever — after printing, on stderr, that it would exit. Measured: with the
/// `[otlp]` row present the process was still alive at 95 s against a
/// one-minute timeout; with it absent it left at 60 s. The unit tests all
/// passed, because every one of them called the predicate with a literal.
///
/// `last` before `since` is not activity: it belongs to a stretch that has
/// already been counted and reset, so treating it as work would make the very
/// first export pin the daemon for good — the same bug in a slower disguise.
///
/// `since` of `None` means the clock is not running: the previous iteration
/// found some other reason to stay, so it will start fresh at `now` and any
/// stamp already on the books is older than the stretch about to begin.
pub(super) fn telemetry_since_idle_began(last: Option<Instant>, since: Option<Instant>) -> bool {
    match (last, since) {
        (Some(last), Some(since)) => last >= since,
        _ => false,
    }
}

/// Whether a scheduled reminder falls inside `horizon` of `now`.
///
/// A past-due instant counts (the difference is negative, so it is inside any
/// horizon): the scheduler is about to fire it on its next tick, and that is
/// the one moment where a shutdown would race a delivery.
///
/// `None` — nothing scheduled — is not work. That is what keeps the feature
/// from being cancelled by a single task with a reminder set for next year: a
/// far-future instant is outside every sane horizon and the daemon is free to
/// go, which is the whole point of D5.
pub(super) fn reminder_due_within(
    next: Option<jiff::Timestamp>,
    now: jiff::Timestamp,
    horizon: Duration,
) -> bool {
    let Some(at) = next else {
        return false;
    };
    match jiff::SignedDuration::try_from(horizon) {
        Ok(horizon) => at.duration_since(now) <= horizon,
        // A horizon too large for a `SignedDuration` (nothing a config file can
        // express, since the setting is capped in minutes) resolves to "stay",
        // because the failure direction that costs nothing is the one that
        // keeps a running daemon running.
        Err(_) => true,
    }
}

/// Advance the idle clock by one observation: `None` while busy, otherwise the
/// instant the current idle stretch began.
///
/// The clock is **not** restarted by a further idle observation — that is the
/// whole content of this function, and getting it backwards (`Some(now)` on
/// every quiet tick) is a daemon that can never reach its deadline, with a
/// suite that stays green because every other part still works.
///
/// It starts at boot rather than at the first disconnect, so a daemon nobody
/// ever connects to still leaves. D5 words the default as "post-last-disconnect"
/// for the auto-spawned case; a spawner that dies before it connects is exactly
/// the lingering ghost that entry is about, and it never produces a disconnect.
pub(super) fn advance_idle_clock(
    previous: Option<Instant>,
    busy: bool,
    now: Instant,
) -> Option<Instant> {
    if busy {
        return None;
    }
    Some(previous.unwrap_or(now))
}

/// Whether an idle daemon has now been idle long enough to leave.
///
/// `timeout` of `None` is the off switch and the reason this is an `Option`
/// rather than a `Duration` the caller pre-checks: "not configured" has to be
/// answerable in the same place as "not long enough yet", or the two conditions
/// end up in two places that must agree — the shape every guard in this file
/// exists to prevent.
pub(super) fn idle_shutdown_due(
    timeout: Option<Duration>,
    idle_since: Option<Instant>,
    now: Instant,
) -> bool {
    match (timeout, idle_since) {
        (Some(timeout), Some(since)) => now.duration_since(since) >= timeout,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
