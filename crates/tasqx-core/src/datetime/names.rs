//! The names of weekdays and months.

use jiff::civil::Weekday;

const WEEKDAY_NAMES: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// Map a weekday name (full or 3-letter) to a `Weekday`. The one spelling
/// table for `due:` and `every`, so the two cannot accept different words.
pub(crate) fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "monday" | "mon" => Weekday::Monday,
        "tuesday" | "tue" | "tues" => Weekday::Tuesday,
        "wednesday" | "wed" => Weekday::Wednesday,
        "thursday" | "thu" | "thur" | "thurs" => Weekday::Thursday,
        "friday" | "fri" => Weekday::Friday,
        "saturday" | "sat" => Weekday::Saturday,
        "sunday" | "sun" => Weekday::Sunday,
        _ => return None,
    })
}

pub(crate) fn weekday_name(w: Weekday) -> &'static str {
    WEEKDAY_NAMES[w.to_monday_zero_offset() as usize]
}

pub(crate) fn weekday_abbr(w: Weekday) -> &'static str {
    &weekday_name(w)[..3]
}

/// `Sep`, `Jan` — the month as a `DUE` cell or a chart axis abbreviates it.
/// `None` above 12; a caller picks its own fallback. Fed `Date::month`
/// (1..=12), so the clamp of 0 and below to `Jan` is never reached.
pub fn month_abbrev(m: i8) -> Option<&'static str> {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES.get((m - 1).max(0) as usize).copied()
}
