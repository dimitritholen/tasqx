//! Notification delivery (DESIGN.md §9).
//!
//! One [`Notifier`] seam, which the daemon takes through
//! `DaemonOptions::notifier` and its tests fill with a collecting double, and
//! one shipped backend: [`LogNotifier`] writes one line to stderr and returns. That is the headless/CI-safe path §9 demands: with no
//! notification transport, delivery is a logged line and exit 0, never an error.
//! Native OS notifications were removed (D261): no shipped build compiled them.
//!
//! **Delivery never fails.** `notify` returns `()`; a failed write is dropped.
//!
//! Quiet by default (§9) is enforced by the *caller*, not here: the scheduler
//! only ever tracks tasks that carry an explicit `remind`.

use std::io::Write;

/// One reminder to deliver. Deliberately flat and owned, so it can cross to the
/// daemon's reminder thread.
#[derive(Debug, Clone)]
pub struct Notification {
    /// The task's stable `short_id`, so a user can act on it (`tasqx done 12`).
    pub short_id: i64,
    /// The task title.
    pub title: String,
    /// Supporting detail (the due date, when there is one).
    pub body: String,
}

impl Notification {
    /// The single stderr line a reminder emits. One format, one place.
    fn log_line(&self) -> String {
        if self.body.is_empty() {
            format!("tasqx reminder: [#{}] {}", self.short_id, self.title)
        } else {
            format!(
                "tasqx reminder: [#{}] {} ({})",
                self.short_id, self.title, self.body
            )
        }
    }

    /// Write [`Self::log_line`] and a newline to `out`. A failed write is
    /// dropped: delivery never fails (§9).
    fn write_log_line(&self, out: &mut impl Write) {
        let _ = writeln!(out, "{}", self.log_line());
    }
}

/// A notification transport. `Send + Sync` so the daemon can share one behind an
/// `Arc` across its reminder thread.
pub trait Notifier: Send + Sync {
    /// Deliver `n`. Infallible by contract: a backend that cannot deliver must
    /// degrade (§9), never propagate an error.
    fn notify(&self, n: &Notification);
}

/// The shipped backend: one stderr line, no dependencies, no failure mode. The
/// default `DaemonOptions::notifier`.
pub(crate) struct LogNotifier;

impl Notifier for LogNotifier {
    fn notify(&self, n: &Notification) {
        n.write_log_line(&mut std::io::stderr().lock());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_line_includes_short_id_title_and_body() {
        let n = Notification {
            short_id: 12,
            title: "Ship the thing".into(),
            body: "due 2026-07-20T17:00:00Z".into(),
        };
        assert_eq!(
            n.log_line(),
            "tasqx reminder: [#12] Ship the thing (due 2026-07-20T17:00:00Z)"
        );
    }

    #[test]
    fn log_line_omits_empty_body() {
        let n = Notification {
            short_id: 3,
            title: "No due date".into(),
            body: String::new(),
        };
        assert_eq!(n.log_line(), "tasqx reminder: [#3] No due date");
    }

    #[test]
    fn the_log_line_is_written_whole_with_one_newline() {
        let mut out = Vec::new();
        Notification {
            short_id: 7,
            title: "quiet".into(),
            body: "due soon".into(),
        }
        .write_log_line(&mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "tasqx reminder: [#7] quiet (due soon)\n"
        );
    }
}
