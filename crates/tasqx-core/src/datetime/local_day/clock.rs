//! What a clock time means here, and what a moment is on the clock here (D382).

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Timestamp};

use super::{edge_of_day, known_zone, whole_day, zone};

/// What sets a moment apart from the whole day whose stored second it falls on.
/// A thousandth of a second, because a browser reads no less.
const MARK: SignedDuration = SignedDuration::from_millis(1);

/// `dt` on the clock here, or `None` when no instant can hold it. A time that the
/// clock skips is as long after the change as it would have been without one, and
/// of a time that comes twice this is the first.
pub(crate) fn typed(dt: DateTime) -> Option<Timestamp> {
    zone().to_timestamp(dt).ok()
}

/// The next `time` on the clock here that is after `now`.
pub(crate) fn next(time: Time, now: Timestamp) -> Option<Timestamp> {
    let tz = zone();
    let here = now.to_zoned(tz.clone()).datetime();
    let today = here.date().to_datetime(time);
    let found = tz.to_ambiguous_timestamp(today);
    let candidates = match found.offset() {
        AmbiguousOffset::Unambiguous { .. } => [found.compatible(), found.compatible()],
        // The clock passed over it, so once the change is behind us it is gone.
        AmbiguousOffset::Gap { .. } if here >= today => return typed(tomorrow(here, time)?),
        AmbiguousOffset::Gap { .. } => [found.compatible(), found.compatible()],
        AmbiguousOffset::Fold { .. } => [found.earlier(), found.later()],
    };
    let mut to_come = candidates.into_iter().flatten().filter(|at| *at > now);
    to_come.next().or_else(|| typed(tomorrow(here, time)?))
}

fn tomorrow(here: DateTime, time: Time) -> Option<DateTime> {
    Some(here.date().tomorrow().ok()?.to_datetime(time))
}

/// `at` as the store holds a time that somebody set. Midnight and the last second
/// of a day in UTC stand for a date without a time there (D53, D104), and a time
/// here can fall on them: 01:00 at UTC+1, 19:00 in New York. That one is stored a
/// thousandth of a second later.
pub(crate) fn as_moment(at: Timestamp) -> Timestamp {
    match edge_of_day(at) {
        Some(_) => at.checked_add(MARK).unwrap_or(at),
        None => at,
    }
}

/// The instant that was typed, without what [`as_moment`] added.
fn unmarked(at: Timestamp) -> Timestamp {
    match at.checked_sub(MARK) {
        Ok(typed) if edge_of_day(typed).is_some() => typed,
        _ => at,
    }
}

/// A stored date taken apart, to move it over the calendar: a whole day from date
/// to date, and a moment at the same time on the clock here.
pub(crate) struct OnCalendar {
    pub(crate) date: Date,
    time: Time,
    tz: TimeZone,
    whole: bool,
}

impl OnCalendar {
    pub(crate) fn of(at: Timestamp) -> OnCalendar {
        let whole = whole_day(at).is_some();
        let tz = if whole { TimeZone::UTC } else { zone() };
        let dt = unmarked(at).to_zoned(tz.clone()).datetime();
        OnCalendar {
            date: dt.date(),
            time: dt.time(),
            tz,
            whole,
        }
    }

    /// The same on `date`.
    pub(crate) fn on(&self, date: Date) -> Option<Timestamp> {
        let at = self.tz.to_timestamp(date.to_datetime(self.time)).ok()?;
        Some(if self.whole { at } else { as_moment(at) })
    }
}

/// `at` on the clock here, in the words of `strftime`.
#[must_use]
pub fn text(at: Timestamp, format: &str) -> String {
    at.to_zoned(zone()).strftime(format).to_string()
}

/// The time of `at` on the clock here, `17:00`.
#[must_use]
pub fn time_text(at: Timestamp) -> String {
    text(at, "%H:%M")
}

/// `at` in RFC 3339 on the clock here, with its offset, so that who reads it back
/// gets the same instant: `2026-12-21T17:00:00+01:00`. In UTC it ends in `Z`.
#[must_use]
pub fn with_offset(at: Timestamp) -> String {
    match in_utc(at) {
        true => at.to_string(),
        false => text(at, "%Y-%m-%dT%H:%M:%S%.f%:z"),
    }
}

/// When something happened, or a lease runs out, as a sentence names it: what the
/// store holds, on the clock here with its offset.
pub(crate) fn stamp_said(iso: &str) -> String {
    iso.parse().map_or_else(|_| iso.to_string(), with_offset)
}

/// A date somebody set, as a sentence names it: `2026-12-25`, or with its time.
pub(crate) fn date_said(iso: &str) -> String {
    match iso.parse().map(whole_day) {
        Ok(Some(day)) => day.to_string(),
        _ => stamp_said(iso),
    }
}

/// How far the clock here is from UTC at `at`: `UTC+01:00`, or `UTC`.
#[must_use]
pub fn offset_text(at: Timestamp) -> String {
    match in_utc(at) {
        true => "UTC".to_string(),
        false => text(at, "UTC%:z"),
    }
}

fn in_utc(at: Timestamp) -> bool {
    zone().to_offset(at).is_zero()
}

/// Which clock this is at `now`: `Europe/Amsterdam (UTC+01:00)`, or the offset
/// alone for a zone without a name.
#[must_use]
pub fn zone_text(now: Timestamp) -> String {
    let Some(tz) = known_zone() else {
        return "UTC, because this computer does not say its time zone".to_string();
    };
    match tz.iana_name() {
        Some(name) if name != "UTC" => format!("{name} ({})", offset_text(now)),
        _ => offset_text(now),
    }
}

#[cfg(test)]
mod tests;
