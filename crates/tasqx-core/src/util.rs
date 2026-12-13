//! Small time helpers shared by the engine.
//!
//! Timestamps are RFC3339 strings; `jiff` is used only to generate "now" and
//! to compute differences (duration tracked, is-future checks). Parsing is
//! best-effort — an unparseable client-supplied date never panics, it simply
//! fails the comparison it feeds.

use jiff::Timestamp;

pub use crate::params::{
    empty_string, opt_array, opt_bool, opt_i64, opt_str, opt_str_array, opt_str_nonempty, opt_u64,
    req_array, req_i64, req_object, req_str, req_str_lookup, req_str_value, require_all, type_of,
};

/// Current instant as an RFC3339 (UTC) string, e.g. `2026-07-15T11:06:10Z`.
pub fn now() -> String {
    crate::clock::now().to_string()
}

/// Parse an RFC3339 timestamp; returns None on anything jiff can't read.
pub fn parse_ts(s: &str) -> Option<Timestamp> {
    s.parse::<Timestamp>().ok()
}

/// Parse an ISO-8601 duration (`PT4H`, `P1DT2H30M`, `PT90M`) into whole
/// seconds. Calendar units use fixed conventions (day=86400s, week=604800s,
/// month≈30d, year≈365d) — good enough for estimate roll-ups.
///
/// Returns None on anything that is not a `P`-prefixed run of digit-runs, each
/// closed by a unit letter (`Y M W D` before a `T`, `H M S` after one) — which
/// is what rejects `1H`, `P`, `PT`, `PT1H30` and `PT1X`. Component ORDER and
/// REPETITION are deliberately not checked: this loop only accumulates, and a
/// `T` may appear anywhere, flipping which meaning `M` carries. So `PT1H1H`
/// sums to 7200 rather than being refused, and `PT1M1H` reads as 3660.
///
/// That leniency does not stay inside this function. `datetime::parse_duration`
/// uses `duration_secs` as the validator for a client-supplied ISO string and
/// then stores that string verbatim, so a `Some` here is proof the value is
/// READABLE by every consumer that reads it back — not proof that what landed
/// in the column is canonical ISO-8601.
pub fn duration_secs(iso: &str) -> Option<i64> {
    let s = iso.trim();
    let mut chars = s.chars();
    if chars.next() != Some('P') {
        return None;
    }
    let mut secs: i64 = 0;
    let mut num = String::new();
    let mut in_time = false;
    let mut saw_any = false;
    for c in chars {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                saw_any = true;
                // Checked throughout: an estimate large enough to overflow is
                // client-supplied (import, JSON API, MCP) and must fail the
                // read, not abort the process. Unchecked `*`/`+=` here made
                // `report` panic in debug and print a wrapped total in release.
                let part = match c {
                    'Y' => n.checked_mul(365 * 86_400)?,
                    'W' => n.checked_mul(604_800)?,
                    'D' => n.checked_mul(86_400)?,
                    'H' if in_time => n.checked_mul(3_600)?,
                    'M' if in_time => n.checked_mul(60)?,
                    'M' => n.checked_mul(30 * 86_400)?, // months (date position)
                    'S' if in_time => n,
                    _ => return None,
                };
                secs = secs.checked_add(part)?;
            }
        }
    }
    if !num.is_empty() || !saw_any {
        return None;
    }
    Some(secs)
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
pub fn is_future_at(s: Option<&str>, now: Timestamp) -> bool {
    match s.and_then(parse_ts) {
        Some(t) => t > now,
        None => false,
    }
}

/// Seconds elapsed between two RFC3339 instants (`later - earlier`), clamped at
/// zero. Returns 0 if either side is missing or unparseable.
pub fn seconds_between(earlier: &Option<String>, later: &str) -> i64 {
    let (Some(a), Some(b)) = (earlier.as_deref().and_then(parse_ts), parse_ts(later)) else {
        return 0;
    };
    let secs = b.as_second() - a.as_second();
    secs.max(0)
}

/// Format a whole number of seconds as an ISO-8601 duration (`PT1H52M`, `PT0S`).
pub fn iso_duration(seconds: i64) -> String {
    if seconds <= 0 {
        return "PT0S".to_string();
    }
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    let mut out = String::from("PT");
    if h > 0 {
        out.push_str(&format!("{h}H"));
    }
    if m > 0 {
        out.push_str(&format!("{m}M"));
    }
    if s > 0 || (h == 0 && m == 0) {
        out.push_str(&format!("{s}S"));
    }
    out
}

/// A whole number of seconds as a person says it: `10m 29s`, `1h 52m`, `2h`,
/// `0s`. For a duration inside a message a human reads; stored values and the
/// JSON API keep [`iso_duration`] (#1124).
pub(crate) fn human_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let parts: Vec<String> = [(s / 3600, "h"), (s % 3600 / 60, "m"), (s % 60, "s")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, u)| format!("{n}{u}"))
        .collect();
    if parts.is_empty() {
        "0s".to_string()
    } else {
        parts.join(" ")
    }
}

/// [`iso_duration`] with a sign: `-PT2H25M` below zero, the unsigned
/// spelling otherwise. For a correction (`tracked_adjustment`, D166), which
/// can go either way; a total is never negative and keeps [`iso_duration`].
pub fn signed_iso_duration(seconds: i64) -> String {
    if seconds < 0 {
        format!("-{}", iso_duration(seconds.saturating_neg()))
    } else {
        iso_duration(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_duration_drops_empty_units() {
        for (secs, want) in [
            (0, "0s"),
            (-5, "0s"),
            (629, "10m 29s"),
            (6720, "1h 52m"),
            (7200, "2h"),
            (3601, "1h 1s"),
        ] {
            assert_eq!(human_duration(secs), want);
        }
    }

    /// `duration_secs` promises `Option` — it must USE it on overflow rather
    /// than aborting the process. A value this large is reachable: it is what
    /// `parse_duration` used to emit for `1000000000000000000w`, and `report`
    /// read it back on every roll-up, panicking in debug and silently wrapping
    /// to garbage in release. The contract is total: no input aborts.
    #[test]
    fn an_overflowing_duration_returns_none_rather_than_panicking() {
        for bad in [
            "P7000000000000000000D",
            "PT999999999999999999H",
            "P9223372036854775807Y",
            "P9223372036854775807W",
            "P4000000000000000000DT9223372036854775807S",
        ] {
            assert_eq!(
                duration_secs(bad),
                None,
                "{bad:?} must be None, not a panic"
            );
        }
    }

    /// The guard must not narrow the range of durations that legitimately work.
    #[test]
    fn ordinary_durations_still_read_back() {
        assert_eq!(duration_secs("PT4H"), Some(14_400));
        assert_eq!(duration_secs("P1DT2H30M"), Some(95_400));
        assert_eq!(duration_secs("P1W"), Some(604_800));
    }
}
