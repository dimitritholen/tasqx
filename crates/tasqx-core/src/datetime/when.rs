//! [`parse_when`]: a date expression and a reference instant to one instant, or
//! a refusal that names what was typed.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::Timestamp;

use super::calendar::resolve_date;
use super::clock_time::{end_of_day, is_time_token, midnight, parse_clock, to_the_second};
use super::local_day::{
    clock, clock_instant, date_marker, ends_at, local_date, local_midnight, whole_day,
};
use crate::error::ApiError;

/// Leading words a human types that carry no date meaning: `--due "at 6pm"` and
/// `--due "on friday"` mean exactly what `6pm` and `friday` mean.
const FILLERS: &[&str] = &["at", "on", "by", "@", "due"];

/// What an expression names, before the store's spelling of it.
enum When {
    /// A date without a time, as the store spells it: its first second, or its
    /// last for the end of a period (D53, D104).
    Day(Timestamp),
    /// A time that somebody typed, or `now`.
    Moment(Timestamp),
    /// An instant in UTC that was written out whole. It is how the store spells
    /// everything, so the first and the last second of a day are that day.
    Stored(Timestamp),
}

/// Parse `input` relative to `now`, returning an RFC3339 (UTC, `…Z`) string.
///
/// `now` is explicit so the function is unit-testable; it is never read from the
/// system clock here. The machine's zone decides which date `today` is (D377) and
/// what a clock time with no offset of its own means (D382).
pub fn parse_when(input: &str, now: Timestamp) -> Result<String, ApiError> {
    let at = match read(input, now)? {
        When::Day(at) | When::Stored(at) => at,
        When::Moment(at) => clock::as_moment(at),
    };
    Ok(at.to_string())
}

fn read(input: &str, now: Timestamp) -> Result<When, ApiError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(ApiError::bad_request("empty date expression"));
    }
    // 1. A full RFC3339 with offset/Z: the instant is unambiguous.
    if let Ok(at) = raw.parse::<Timestamp>() {
        let in_utc = raw.ends_with(['Z', 'z']) || raw.ends_with("+00:00");
        return Ok(if in_utc {
            When::Stored(at)
        } else {
            When::Moment(at)
        });
    }
    // 2. A naive datetime, which is one on the clock here.
    if let Some(dt) = naive_datetime(raw) {
        return moment(clock::typed(dt), raw);
    }
    // 3. A bare ISO date → that day (D53).
    if let Ok(d) = raw.parse::<Date>() {
        return day(d, midnight(), raw);
    }
    // 4. Keyword / relative grammar.
    words(raw, now)
}

/// `2026-07-20T17:00[:SS]`, or with a space. Gated on a literal `:`: `jiff`'s
/// `DateTime` parser also accepts a bare date (defaulting the time to midnight),
/// and that is a day.
fn naive_datetime(raw: &str) -> Option<DateTime> {
    if !raw.contains(':') {
        return None;
    }
    let norm = raw.replacen(' ', "T", 1);
    let with_seconds = format!("{norm}:00");
    norm.parse().or_else(|_| with_seconds.parse()).ok()
}

/// The keyword and relative forms, with or without a time behind them.
fn words(raw: &str, now: Timestamp) -> Result<When, ApiError> {
    let lower = raw.to_ascii_lowercase();
    let mut tokens: Vec<&str> = lower.split_whitespace().collect();

    // Peel off a trailing time token (`… 17:00`, `… 9am`).
    let last = tokens.last().filter(|t| is_time_token(t));
    let time = last.and_then(|t| parse_clock(t));
    if time.is_some() {
        tokens.pop();
    }

    // Peel leading filler words (`at 6pm`, `on friday`, `by monday 5pm`). These
    // carry no meaning, so a grammar that is "forgiving by default" must not
    // trip over them — but the forgiveness is LEADING-only and deliberately so:
    // `at fridya` still has to fail rather than silently resolve to something
    // the user never typed.
    let named = tokens.iter().position(|t| !FILLERS.contains(t));
    let tokens = &tokens[named.unwrap_or(tokens.len())..];

    match (tokens, time) {
        // The one keyword that answers with the exact instant rather than a
        // calendar day (#144). No trailing time combines with it.
        (["now"], None) => Ok(When::Moment(now)),
        // Filler and nothing else (`at`) names no date.
        ([], None) => Err(unparseable(raw)),
        ([], Some(time)) => moment(clock::next(time, now), raw),
        (_, time) => {
            let date = resolve_date(tokens, local_date(now)).ok_or_else(|| unparseable(raw))?;
            match time {
                Some(time) => moment(clock::typed(date.to_datetime(time)), raw),
                // `due:today` typed at noon must not already be overdue: the end
                // of a period lasts until its last second (D104).
                None if is_period_end(tokens) => day(date, end_of_day(), raw),
                None => day(date, midnight(), raw),
            }
        }
    }
}

fn moment(at: Option<Timestamp>, raw: &str) -> Result<When, ApiError> {
    at.map(When::Moment).ok_or_else(|| out_of_range(raw))
}

/// A date without a time, on the second of its day in UTC that stands for it.
fn day(date: Date, edge: Time, raw: &str) -> Result<When, ApiError> {
    let at = TimeZone::UTC.to_timestamp(date.to_datetime(edge));
    at.map(When::Day).map_err(|_| out_of_range(raw))
}

/// Which side of a window a bound closes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// `since`, `from`, `completed.after:`.
    Start,
    /// `until`, `completed.before:`. What falls on it is outside the window.
    End,
}

/// [`parse_when`] for a bound that is compared with stamps, such as when a task
/// was completed: a day is where that day begins here (D377). `today` is a
/// deadline to [`parse_when`], so the last second of the day; here it begins
/// with the day like the date does, and as an end it holds the day whole, as do
/// `eom` and the like. An instant or a clock is taken as typed, also one that
/// falls on midnight UTC.
pub fn parse_moment(input: &str, now: Timestamp, side: Side) -> Result<Timestamp, ApiError> {
    let when = match read(input, now)? {
        When::Moment(at) | When::Stored(at) => return Ok(at),
        When::Day(when) => when,
    };
    let last = input.split_whitespace().last().unwrap_or_default();
    Ok(match (side, whole_day(when)) {
        (Side::Start, Some(day)) if last.eq_ignore_ascii_case("today") => local_midnight(day),
        (Side::End, Some(day)) if when != date_marker(day) => ends_at(when),
        _ => clock_instant(when),
    })
}

/// The one refusal for a date expression this grammar cannot read. It is a
/// function because it is reachable from two places, and two copies of a message
/// carrying an examples list are two things to keep in step.
///
/// The unit note is deliberate: `"in 3 days"` reads as a general "in N <unit>"
/// grammar, but the offsets here are day-scale and larger only (days, weeks,
/// months, years) — `"in 1 hour"` is refused by this same
/// grammar, and without saying so the refusal reads as a bug rather than a
/// boundary (audit #231.3). Hour/minute offsets are `remind`'s and `est`'s
/// grammar (`parse_duration`), not this one.
fn unparseable(raw: &str) -> ApiError {
    ApiError::bad_request(format!(
        "could not parse date: {raw:?} (try e.g. tomorrow, friday, \
         2026-07-20, \"in 3 days\" (day/week/month/year offsets only, no \
         hours/minutes), eom, or 2026-07-20T17:00)"
    ))
}

/// The refusal for a date this grammar read PERFECTLY WELL and cannot store.
///
/// It used to be `jiff`'s own words — "parameter 'Unix timestamp seconds' is not
/// in the required range of -377705023201..=253402207200" — which named neither
/// the value the user typed nor anything they could type instead. Every other
/// rejection in this tool names the offending value and the way out, so this one
/// does too, in the shape [`unparseable`] uses.
///
/// The bounds are DERIVED from `jiff`'s own limits rather than typed in, so the
/// number in the message cannot drift away from the number being enforced when
/// the crate moves. They print as civil UTC datetimes because that is the
/// spelling the user typed in, not the epoch seconds the library counts in.
fn out_of_range(raw: &str) -> ApiError {
    let lo = Timestamp::MIN.to_zoned(TimeZone::UTC).datetime();
    // Truncated to the second: `…T22:00:00.999999999` is noise in a hint, and
    // dropping the fraction moves the stated ceiling DOWN, so everything the
    // message says is storable really is. (The floor carries no fraction, and
    // truncating it would move it the wrong way, so it is left alone.)
    let hi = to_the_second(Timestamp::MAX.to_zoned(TimeZone::UTC).datetime());
    ApiError::bad_request(format!(
        "date out of range: {raw:?} (tasqx stores instants from {lo} to {hi} UTC; \
         try e.g. 2026-07-20 or 2026-07-20T17:00)"
    ))
}

/// Whether `tokens` spells one of the period-end keywords (`today`, `eod`,
/// `eow`, `eom`, `eoy`, and their `end of <period>` long forms). These name a
/// whole day/week/month/year, not the instant it begins, so they are the last
/// second of the period — unlike a literal day reference (`tomorrow`, an absolute
/// date), which keeps midnight.
fn is_period_end(tokens: &[&str]) -> bool {
    matches!(
        tokens,
        ["today"]
            | ["eod"]
            | ["end", "of", "day"]
            | ["eow"]
            | ["end", "of", "week"]
            | ["eom"]
            | ["end", "of", "month"]
            | ["eoy"]
            | ["end", "of", "year"]
    )
}
