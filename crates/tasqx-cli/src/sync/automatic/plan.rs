//! When the next automatic sync is due. It counts in [`Instant`]s, which a clock
//! that is put back does not move, and it starts nothing itself.

use std::time::{Duration, Instant, SystemTime};

/// How long each part takes (D366).
#[derive(Debug, Clone)]
pub(crate) struct Times {
    /// Between two looks at the setting and the log.
    pub(crate) look: Duration,
    /// Nothing changed for this long: the burst is over.
    pub(crate) quiet: Duration,
    /// A burst that goes on is synced this long after it began.
    pub(crate) most: Duration,
    /// Between two looks at what other computers sent.
    pub(crate) every: Duration,
    /// After each failure in a row; the last one stays.
    pub(crate) after_failures: Vec<Duration>,
    /// After a failure that only a person can end.
    pub(crate) for_a_person: Duration,
    /// After one that gave way.
    pub(crate) again: Duration,
    /// One that takes longer than this is stopped.
    pub(crate) longest: Duration,
    /// Print a line after each look. A test that says nothing happened counts
    /// them.
    pub(crate) tells: bool,
}

impl Default for Times {
    fn default() -> Times {
        const MINUTE: u64 = 60;
        let secs = Duration::from_secs;
        Times {
            look: secs(2),
            // An agent files a few tasks a second apart, and a person types
            // the next command within some seconds: each is one sync, not ten.
            quiet: secs(10),
            // An agent can go on for hours. The other computer is at most this
            // far behind.
            most: secs(2 * MINUTE),
            // A look downloads the whole copy, so not every few seconds.
            every: secs(5 * MINUTE),
            after_failures: [5, 10, 20, 30].map(|m| secs(m * MINUTE)).to_vec(),
            for_a_person: secs(6 * 60 * MINUTE),
            again: secs(30),
            // Three attempts of a pull and a push, each at its own limit.
            longest: secs(30 * MINUTE),
            tells: false,
        }
    }
}

impl Times {
    /// All of them this many times shorter, for a test that cannot wait.
    pub(crate) fn divided_by(self, by: u32) -> Times {
        let by = by.max(1);
        Times {
            look: self.look / by,
            quiet: self.quiet / by,
            most: self.most / by,
            every: self.every / by,
            after_failures: self.after_failures.iter().map(|t| *t / by).collect(),
            for_a_person: self.for_a_person / by,
            again: self.again / by,
            longest: self.longest,
            tells: by > 1,
        }
    }
}

/// What the store looks like at one moment, when there is something to keep in
/// sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    /// The last event in its log.
    pub(super) last: String,
    /// The last one that the remote holds, or `None` when no sync has said.
    pub(super) mark: Option<String>,
    /// When its connection was last written: by a setup, or by a sync.
    pub(super) written: Option<SystemTime>,
}

/// How an automatic sync ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    Well,
    /// Another one had the lock, or a person was waiting for it.
    GaveWay,
    Badly,
    /// Badly, and trying again changes nothing.
    ForAPerson,
}

/// Changes that no sync has taken along yet.
struct Burst {
    began: Instant,
    latest: Instant,
    last: String,
}

pub(super) struct Plan {
    times: Times,
    /// Not before this.
    hold: Instant,
    /// The next look at the remote.
    next: Instant,
    burst: Option<Burst>,
    failures: usize,
    /// `Seen::written` as the last look had it.
    written: Option<Option<SystemTime>>,
}

impl Plan {
    /// Due at once: what happened while no daemon ran is not known.
    pub(super) fn new(times: Times, now: Instant) -> Plan {
        Plan {
            times,
            hold: now,
            next: now,
            burst: None,
            failures: 0,
            written: None,
        }
    }

    /// Whether a sync is due.
    pub(super) fn is_due(&mut self, now: Instant, seen: &Seen) -> bool {
        self.notice_a_person(now, seen);
        self.notice_a_change(now, seen);
        let burst = self.burst.as_ref().is_some_and(|burst| {
            now >= burst.latest + self.times.quiet || now >= burst.began + self.times.most
        });
        now >= self.hold && (burst || now >= self.next)
    }

    /// The connection was written by somebody else: a person set it up again
    /// or synced, so what failed before is worth another try.
    fn notice_a_person(&mut self, now: Instant, seen: &Seen) {
        let before = self.written.replace(seen.written);
        if before.is_none_or(|before| before == seen.written) {
            return;
        }
        self.failures = 0;
        self.hold = now;
        self.next = match seen.mark {
            Some(_) => now + self.times.every,
            None => now,
        };
    }

    fn notice_a_change(&mut self, now: Instant, seen: &Seen) {
        if seen.mark.as_ref() == Some(&seen.last) {
            self.burst = None;
            return;
        }
        let burst = self.burst.get_or_insert_with(|| Burst {
            began: now,
            latest: now,
            last: seen.last.clone(),
        });
        if burst.last != seen.last {
            burst.latest = now;
            burst.last.clone_from(&seen.last);
        }
    }

    /// The one that was due has ended. `written`: what it left the connection
    /// at, which is not a person's doing. `None` when one came since.
    pub(super) fn ended(&mut self, now: Instant, how: Ended, written: Option<SystemTime>) {
        self.written = Some(written);
        self.burst = None;
        self.failures = match how {
            Ended::Well => 0,
            Ended::GaveWay => self.failures,
            Ended::Badly | Ended::ForAPerson => self.failures + 1,
        };
        let wait = match how {
            Ended::Well => self.times.every,
            Ended::GaveWay => self.times.again,
            Ended::Badly => self.after_failures(),
            Ended::ForAPerson => self.times.for_a_person,
        };
        self.next = now + wait;
        self.hold = match how {
            Ended::Well => now,
            _ => self.next,
        };
    }

    fn after_failures(&self) -> Duration {
        let steps = &self.times.after_failures;
        let step = self.failures.clamp(1, steps.len().max(1)) - 1;
        steps.get(step).copied().unwrap_or(self.times.every)
    }
}

#[cfg(test)]
mod tests;
