//! The current instant, reading a stored one, and comparing the two.

use jiff::tz::TimeZone;
use jiff::Timestamp;

/// The start (00:00:00 UTC) of the UTC day containing `ts`.
///
/// Every date this tool stores is either a clean midnight or a clock minute a
/// human typed — except a recurrence spawned with no `due`/`scheduled` to
/// advance, which used to anchor on the raw completion `Timestamp` and carry
/// its nanoseconds forward forever (audit #231.2: `2026-09-12T10:43:05.798…Z`,
/// truncated unreadably in the DUE column, drifting a little further each
/// cycle). Anchoring such a spawn on this function's return value instead
/// gives it the same clean boundary as every other date.
pub(crate) fn day_start_utc(ts: Timestamp) -> Timestamp {
    ts.to_zoned(TimeZone::UTC)
        .date()
        .to_zoned(TimeZone::UTC)
        .expect("UTC has no gaps or ambiguous times")
        .timestamp()
}

/// Current instant as an RFC3339 (UTC) string, e.g. `2026-07-15T11:06:10Z`.
pub fn now() -> String {
    crate::clock::now().to_string()
}

/// Parse an RFC3339 timestamp; returns None on anything jiff can't read.
pub fn parse_ts(s: &str) -> Option<Timestamp> {
    s.parse::<Timestamp>().ok()
}

/// True when `s` parses to a timestamp strictly after `now`.
///
/// `now` is a parameter, not `Timestamp::now()`, because its first reader —
/// [`crate::types::effective_status`] — is a time-driven state transition and
/// has to be testable on both sides of its boundary without sleeping. A
/// second reader, `Engine::backlog_escape_hint`, asks the same question for a
/// diagnostic rather than a transition and does not need that rigor, but
/// takes `now` as a parameter anyway rather than retyping the check against a
/// fresh clock read.
pub(crate) fn is_future_at(s: Option<&str>, now: Timestamp) -> bool {
    match s.and_then(parse_ts) {
        Some(t) => t > now,
        None => false,
    }
}

/// Seconds elapsed from an RFC3339 instant to `later` (`later - earlier`),
/// clamped at zero. Returns 0 if `earlier` is missing or unparseable.
pub(crate) fn seconds_between(earlier: Option<&str>, later: Timestamp) -> i64 {
    let Some(a) = earlier.and_then(parse_ts) else {
        return 0;
    };
    let secs = later.as_second() - a.as_second();
    secs.max(0)
}
