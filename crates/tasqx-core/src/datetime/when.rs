//! [`parse_when`]: a date expression and a reference instant to one instant, or
//! a refusal that names what was typed.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::Timestamp;

use super::calendar::resolve_date;
use super::clock_time::{end_of_day, is_time_token, midnight, parse_clock, to_the_second};
use super::local_day::{
    clock_instant, date_marker, ends_at, local_date, local_midnight, typed_date, whole_day,
};
use crate::error::ApiError;

/// Leading words a human types that carry no date meaning: `--due "at 6pm"` and
/// `--due "on friday"` mean exactly what `6pm` and `friday` mean.
const FILLERS: &[&str] = &["at", "on", "by", "@", "due"];

/// Parse `input` relative to `now`, returning an RFC3339 (UTC, `…Z`) string.
///
/// `now` is explicit so the function is unit-testable; it is never read from the
/// system clock here. The machine's zone decides one thing, which date `today`
/// is (D377). A clock time with no offset of its own is UTC (D132).
pub fn parse_when(input: &str, now: Timestamp) -> Result<String, ApiError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err(ApiError::bad_request("empty date expression"));
    }

    // 1. A full RFC3339 with offset/Z: the instant is unambiguous — normalize.
    if let Ok(ts) = raw.parse::<Timestamp>() {
        return Ok(ts.to_string());
    }

    // 2. A naive datetime (`2026-07-20T17:00[:SS]`, or with a space) — a
    //    clock time with no offset of its own, which is a UTC clock (D132).
    //    Gated on a literal `:` in `raw`: `jiff`'s `DateTime` parser also
    //    accepts a bare date (defaulting the time to midnight), and a date is
    //    branch 3's to answer.
    if raw.contains(':') {
        let norm = raw.replacen(' ', "T", 1);
        for cand in [norm.clone(), format!("{norm}:00")] {
            if let Ok(dt) = cand.parse::<DateTime>() {
                return finish(dt, raw);
            }
        }
    }
    // 3. A bare ISO date → that day at 00:00 UTC (D53).
    if let Ok(d) = raw.parse::<Date>() {
        return finish(DateTime::from_parts(d, midnight()), raw);
    }

    // 4. Keyword / relative grammar. Work lowercased and tokenized.
    let lower = raw.to_ascii_lowercase();
    let mut tokens: Vec<&str> = lower.split_whitespace().collect();

    // Peel off a trailing time token (`… 17:00`, `… 9am`).
    let mut time: Option<Time> = None;
    if let Some(last) = tokens.last() {
        if is_time_token(last) {
            if let Some(t) = parse_clock(last) {
                time = Some(t);
                tokens.pop();
            }
        }
    }

    // Peel leading filler words (`at 6pm`, `on friday`, `by monday 5pm`). These
    // carry no meaning, so a grammar that is "forgiving by default" must not
    // trip over them — but the forgiveness is LEADING-only and deliberately so:
    // `at fridya` still has to fail rather than silently resolve to something
    // the user never typed.
    while let Some(first) = tokens.first() {
        if FILLERS.contains(first) {
            tokens.remove(0);
        } else {
            break;
        }
    }

    // `now` is the one keyword that answers with the exact instant rather than
    // a calendar day, so it is handled before `today`/`resolve_date` ever
    // reduce anything to a `Date` — there is no `Date` that would represent it
    // (#144). No trailing time combines with it: `now 17:00` is not a spelling
    // this grammar models, so it falls through to the ordinary keyword path
    // below and is refused like any other unmodelled token.
    if tokens == ["now"] && time.is_none() {
        return Ok(now.to_string());
    }

    // Empty tokens now has two causes: a clock was peeled (`6pm` — a real bare
    // time), or the input was filler and nothing else (`at`). Only the first is
    // a date; the second is a bad request, not "today at midnight".
    let bare_time = tokens.is_empty();
    if bare_time && time.is_none() {
        return Err(unparseable(raw));
    }

    // A day is one of the local calendar (D377). A bare clock names no day: it is
    // the next such time on UTC's clock, so it counts from UTC's date (D132).
    let date = if bare_time {
        typed_date(now)
    } else {
        resolve_date(&tokens, local_date(now)).ok_or_else(|| unparseable(raw))?
    };

    // Period-end keywords (`today`, `eod`, `eow`, `eom`, `eoy`) name a deadline
    // that lasts the whole period, not the instant it starts: `due:today` typed
    // at noon must not already be overdue. Absent an explicit trailing time,
    // they resolve to the last second of the period rather than midnight; an
    // absolute date (`2026-07-20`) or a relative day (`tomorrow`) still resolves
    // to midnight, the store's spelling of a date without a time (D53).
    let t = if !bare_time && time.is_none() && is_period_end(&tokens) {
        end_of_day()
    } else {
        time.unwrap_or_else(midnight)
    };
    let out = finish(DateTime::from_parts(date, t), raw)?;

    // A bare time already past today rolls forward to tomorrow.
    if bare_time {
        let dt = DateTime::from_parts(date, t);
        // The same conversion `finish` makes, through the same helper, so the
        // same failure cannot acquire a second wording here.
        let ts = to_instant(dt, raw)?;
        if ts <= now {
            let tomorrow = date.tomorrow().map_err(|_| out_of_range(raw))?;
            return finish(DateTime::from_parts(tomorrow, t), raw);
        }
    }

    Ok(out)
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
    let when = to_timestamp(&parse_when(input, now)?)?;
    let last = input.split_whitespace().last().unwrap_or_default();
    let clock = input.contains(':') || is_time_token(last) || last.eq_ignore_ascii_case("now");
    let Some(day) = whole_day(when).filter(|_| !clock) else {
        return Ok(when);
    };
    Ok(match side {
        Side::Start if last.eq_ignore_ascii_case("today") => local_midnight(day),
        Side::End if when != date_marker(day) => ends_at(when),
        _ => clock_instant(when),
    })
}

/// [`parse_when`] answers in RFC 3339, so this fails only when that changes.
fn to_timestamp(when: &str) -> Result<Timestamp, ApiError> {
    when.parse().map_err(|_| {
        ApiError::internal(format!(
            "a date resolved to an unreadable instant: {when:?}"
        ))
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

/// The one civil-to-instant conversion, so its one failure has one message.
///
/// UTC has no gaps and no folds, so the only way this fails is "outside the
/// representable instant range" — which is what makes the error worth trusting
/// without inspecting it. Reading the library's error text to find that out
/// would be the same leak this function exists to close, pointed the other way.
fn to_instant(dt: DateTime, raw: &str) -> Result<Timestamp, ApiError> {
    Ok(dt
        .to_zoned(TimeZone::UTC)
        .map_err(|_| out_of_range(raw))?
        .timestamp())
}

/// Convert a naive civil datetime, read as UTC, to an RFC3339 (UTC) string.
fn finish(dt: DateTime, raw: &str) -> Result<String, ApiError> {
    Ok(to_instant(dt, raw)?.to_string())
}

/// Whether `tokens` spells one of the period-end keywords (`today`, `eod`,
/// `eow`, `eom`, `eoy`, and their `end of <period>` long forms). These name a
/// whole day/week/month/year, not the instant it begins, so [`parse_when`]
/// anchors them to the period's last second rather than midnight — unlike a
/// literal day reference (`tomorrow`, an absolute date), which keeps midnight.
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
