//! How the page spells counts, ages and dates.

use jiff::civil::Date;
use jiff::Timestamp;
use tasqx_core::datetime::local_day::clock;

/// Seconds from `b` to `a`, never negative.
pub(super) fn secs(a: Timestamp, b: Timestamp) -> i64 {
    (a.as_second() - b.as_second()).max(0)
}

/// `5h`, `3d`, `2w`.
pub(super) fn age_text(s: i64) -> String {
    let h = s as f64 / 3600.0;
    if h < 24.0 {
        format!("{}h", (h.round() as i64).max(1))
    } else if h / 24.0 < 14.0 {
        format!("{}d", (h / 24.0).round() as i64)
    } else {
        format!("{}w", (h / 168.0).round() as i64)
    }
}

/// `n task` / `n tasks`.
pub(super) fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// `+3`, `−2` (a real minus sign), `±0`.
pub(super) fn signed(d: i64) -> String {
    match d {
        d if d > 0 => format!("+{d}"),
        d if d < 0 => format!("−{}", -d),
        _ => "±0".to_string(),
    }
}

pub(super) fn short_date(d: Date) -> String {
    d.strftime("%-d %b").to_string()
}

pub(super) fn long_date(d: Date) -> String {
    d.strftime("%-d %b %Y").to_string()
}

pub(super) fn day_name(d: Date) -> String {
    d.strftime("%a %-d %b").to_string()
}

/// `24 Sep – 30 Sep 2026`, or both years when they differ.
pub(super) fn range(a: Date, b: Date) -> String {
    if a == b {
        long_date(b)
    } else if a.year() == b.year() {
        format!("{} – {}", short_date(a), long_date(b))
    } else {
        format!("{} – {}", long_date(a), long_date(b))
    }
}

/// `24 Sep 2026 17:00 UTC+02:00`: the page is read on other computers too, so its
/// one full stamp says which clock it is on (D382).
pub(super) fn stamp(t: Timestamp) -> String {
    format!(
        "{} {}",
        clock::text(t, "%-d %b %Y %H:%M"),
        clock::offset_text(t)
    )
}
