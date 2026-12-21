//! The throttle on failure lines that a tick would otherwise repeat for ever.

use std::collections::HashMap;

use crate::log::Logger;

/// Rate-limits the daemon's transient-failure lines to one per *subject* per
/// state change, where the subject is the task the message is about.
///
/// This used to be a single `Option<String>` plus an argument-less `recovered()`,
/// which bounded nothing in practice. Every message embeds the task's `short_id`,
/// so two tasks failing in the same tick produced two alternating strings: each
/// call differed from the immediately preceding one, so each call was a
/// "transition" and each one printed, every tick, for as long as the fault
/// lasted. And `recovered()` cleared the single slot on *any* successful write,
/// so one task completing normally re-armed the log line of a different task
/// that was still failing — defeating the throttle without even needing two
/// concurrent failures. At `REMINDER_TICK_MS` either case is five stderr lines
/// a second, on a daemon whose stderr the CLI inherits rather than nulls.
///
/// Recovery is implicit and per subject: a task that stops failing simply stops
/// appearing in `current`, so its next failure prints again. That also bounds
/// the maps to the tasks that actually failed in the last two ticks — no entry
/// can outlive the failure that created it, which a `HashMap` keyed off a
/// long-lived `report`/`recovered` pair could not promise.
#[derive(Default)]
pub(super) struct ErrorTransition {
    /// What each subject reported during the previous tick.
    previous: HashMap<i64, String>,
    /// What each subject has reported so far in this tick.
    pub(super) current: HashMap<i64, String>,
}

impl ErrorTransition {
    /// Open a tick. Whatever was reported in the last tick becomes the
    /// suppression baseline; whatever is not re-reported has recovered.
    pub(super) fn begin_tick(&mut self) {
        self.previous = std::mem::take(&mut self.current);
    }

    /// Record `message` against `subject`; `true` if it is new for that subject
    /// (this tick or the last), i.e. worth printing.
    pub(super) fn enter(&mut self, subject: i64, message: &str) -> bool {
        let seen = self
            .current
            .get(&subject)
            .or_else(|| self.previous.get(&subject));
        let repeat = seen.is_some_and(|previous| previous == message);
        self.current.insert(subject, message.to_string());
        !repeat
    }

    pub(super) fn report(&mut self, subject: i64, message: String, logger: &dyn Logger) {
        if self.enter(subject, &message) {
            logger.log("daemon", &message);
        }
    }

    /// Carry `subject`'s last report into this tick without printing it, for a
    /// subject that was not tried this tick and so has not recovered.
    pub(super) fn carry(&mut self, subject: i64) {
        if let Some(message) = self.previous.remove(&subject) {
            self.current.insert(subject, message);
        }
    }
}

#[cfg(test)]
mod tests;
