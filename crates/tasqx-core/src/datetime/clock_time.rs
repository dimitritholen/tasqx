//! A clock time within a day: the ones a date falls back on, and reading one.

use jiff::civil::{DateTime, Time};

/// `dt` with its sub-second part dropped.
pub(super) fn to_the_second(dt: DateTime) -> DateTime {
    let t = Time::new(dt.hour(), dt.minute(), dt.second(), 0)
        .expect("the components came from a Time that already validated");
    DateTime::from_parts(dt.date(), t)
}

pub(super) fn midnight() -> Time {
    Time::new(0, 0, 0, 0).expect("midnight is a valid time")
}

/// The last second of a day — what a period-end keyword resolves to instead of
/// midnight, so a deadline lasts the period rather than expiring at its start.
pub(super) fn end_of_day() -> Time {
    Time::new(23, 59, 59, 0).expect("23:59:59 is a valid time")
}

/// A trailing token counts as a clock only if it carries a `:` or an am/pm
/// suffix — so a bare number (a year, an offset count) is never mistaken for a
/// time.
pub(super) fn is_time_token(tok: &str) -> bool {
    let t = tok.to_ascii_lowercase();
    (t.ends_with("am") || t.ends_with("pm") || t.contains(':')) && parse_clock(&t).is_some()
}

/// Parse a clock token: `17:00`, `17:00:30`, `9am`, `5pm`, `9:30am`.
pub(super) fn parse_clock(tok: &str) -> Option<Time> {
    let t = tok.trim().to_ascii_lowercase();
    let (body, pm) = if let Some(x) = t.strip_suffix("am") {
        (x.trim().to_string(), Some(false))
    } else if let Some(x) = t.strip_suffix("pm") {
        (x.trim().to_string(), Some(true))
    } else {
        (t, None)
    };
    let parts: Vec<&str> = body.split(':').collect();
    let mut h: i8 = parts.first()?.parse().ok()?;
    let m: i8 = match parts.get(1) {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    let sec: i8 = match parts.get(2) {
        Some(s) => s.parse().ok()?,
        None => 0,
    };
    if let Some(is_pm) = pm {
        if !(1..=12).contains(&h) {
            return None;
        }
        if is_pm && h != 12 {
            h += 12;
        }
        if !is_pm && h == 12 {
            h = 0;
        }
    }
    Time::new(h, m, sec, 0).ok()
}
