//! Instants and durations as words.

use jiff::civil::Date;
use jiff::Timestamp;

use crate::datetime::local_day::{
    clock::with_offset,
    deadline_date,
    distance::{distance, Distance},
    local_date, whole_day,
};

/// How instants and durations are written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimeFormat {
    /// `2026-07-29T09:00:58Z` — exact, sortable, unambiguous across locales.
    Iso,
    /// `2 hours ago` — readable, and time-dependent by construction.
    Relative,
    /// Both, the relative form in parentheses. The default: it costs one line
    /// of width and removes the reason most readers would need to change it.
    Both,
}

/// Everything the renderer needs beyond the task itself.
pub struct DetailOpts {
    /// How instants and durations are written.
    pub time: TimeFormat,
    /// The reference point for relative formatting. A parameter, never a
    /// `Timestamp::now()` call, so the output is reproducible and testable.
    pub now: Timestamp,
}

/// Format a date somebody set, such as a deadline, per `opts.time`: how far
/// off it is, is counted by [`distance`] (D387). When something happened is
/// [`fmt_stamp`]'s.
///
/// Under `Both` a moment is on the clock here with its offset (D382), so an agent
/// can tell a person the time and hand the same text back. A whole day stays as it
/// is stored, which reads back as that day.
///
/// An unparseable value falls back to itself. The store holds RFC-3339 strings,
/// so this should not happen — but "should not" is not "cannot", and a detail
/// view is the wrong place to discover that by panicking.
///
/// `pub`: the CLI's own `render::task_detail` (D78's rail card) reuses this
/// rather than keeping a second copy of the humanizing vocabulary, so `show`
/// and `tasqx_get_task` agree on what "in 2 days" means without two readers to
/// keep in sync. The layout stays separate — this converges the *values*, not
/// the theme-dependent rendering D49 kept out of this module on purpose.
pub fn fmt_instant(iso: &str, opts: &DetailOpts) -> String {
    fmt_at(iso, opts, far_off, set_text)
}

/// [`fmt_instant`] for when something happened, or a lease runs out: a moment,
/// also one that falls on midnight UTC.
pub fn fmt_stamp(iso: &str, opts: &DetailOpts) -> String {
    fmt_at(iso, opts, humanize_ago, |_, at| with_offset(at))
}

/// A date somebody set, as text that reads back as the same one.
fn set_text(iso: &str, at: Timestamp) -> String {
    match whole_day(at) {
        Some(_) => iso.to_string(),
        None => with_offset(at),
    }
}

fn fmt_at(
    iso: &str,
    opts: &DetailOpts,
    words: fn(Timestamp, Timestamp) -> String,
    text: fn(&str, Timestamp) -> String,
) -> String {
    if iso.is_empty() {
        return String::new();
    }
    let Ok(then) = iso.parse::<Timestamp>() else {
        return iso.to_string();
    };
    let rel = words(then, opts.now);
    match opts.time {
        TimeFormat::Iso => iso.to_string(),
        TimeFormat::Relative => rel,
        TimeFormat::Both => format!("{} ({rel})", text(iso, then)),
    }
}

/// Format one ISO-8601 duration per `opts.time`. Anything the shared reader
/// cannot read falls back to the raw string.
///
/// The reader is [`crate::datetime::duration_secs`] — the same one `parse_duration`
/// validates against and `report` sums with — and NOT a local one. A private
/// copy here recognised only D/H/M/S, so `estimate:P2W` (which the store's
/// validator accepts verbatim) rendered as the literal `P2W` under
/// `TimeFormat::Relative`, and its unchecked arithmetic reintroduced the very
/// overflow panic `duration_secs`' checked form exists to prevent. One
/// vocabulary, one overflow policy, one place to change either.
///
/// `pub` for the same reason as [`fmt_instant`]: the CLI detail view shares it.
pub fn fmt_duration(iso: &str, opts: &DetailOpts) -> String {
    if iso.is_empty() {
        return String::new();
    }
    let Some(secs) = crate::datetime::duration_secs(iso) else {
        return iso.to_string();
    };
    let human = dur_compact(secs);
    match opts.time {
        TimeFormat::Iso => iso.to_string(),
        TimeFormat::Relative => human,
        TimeFormat::Both => format!("{iso} ({human})"),
    }
}

/// "2 hours ago" / "in 1 day". Coarse on purpose: a detail view answers "roughly
/// when", and the exact instant is one `TimeFormat` away for anyone who needs it.
pub(super) fn humanize_ago(then: Timestamp, now: Timestamp) -> String {
    let secs = now.as_second() - then.as_second();
    if secs.abs() < 60 {
        return "just now".to_string();
    }
    ago_or_in(&humanize_span(secs.abs()), secs < 0)
}

/// [`humanize_ago`] for a deadline, on the days of [`distance`].
fn far_off(at: Timestamp, now: Timestamp) -> String {
    match distance(at, now) {
        Distance::Days(days) => ago_or_in(&plural(days.abs(), "day"), days > 0),
        Distance::Today => "today".to_string(),
        // Hours to the end, also of the day of 25 that the clock change makes.
        Distance::Seconds(secs) if secs.abs() >= 86_400 => {
            ago_or_in(&plural(round_div(secs.abs(), 3_600), "hour"), secs > 0)
        }
        Distance::Seconds(_) => humanize_ago(at, now),
    }
}

fn ago_or_in(span: &str, ahead: bool) -> String {
    if ahead {
        format!("in {span}")
    } else {
        format!("{span} ago")
    }
}

/// The four buckets `humanize_span` walks: `(threshold, prose word, divisor)`,
/// ascending. The first row whose threshold `secs` is strictly under decides
/// the bucket; the last row is the catch-all (its threshold is `i64::MAX`, so
/// a `secs` of exactly `i64::MAX` falls through to [`time_bucket`]'s fallback
/// rather than being compared against it — see there).
const TIME_UNITS: [(i64, &str, i64); 4] = [
    (60, "second", 1),
    (3_600, "minute", 60),
    (86_400, "hour", 3_600),
    (i64::MAX, "day", 86_400),
];

/// The bucket `secs` falls into: `(prose word, divisor)`. Falls
/// back to the last row rather than comparing `secs < i64::MAX` (which is
/// false for `secs == i64::MAX` itself) — the fallback IS the last row's own
/// payload, so every input still lands in the days bucket the original
/// catch-all arm covered.
fn time_bucket(secs: i64) -> (&'static str, i64) {
    let &(_, word, divisor) = TIME_UNITS
        .iter()
        .find(|(threshold, ..)| secs < *threshold)
        .unwrap_or_else(|| TIME_UNITS.last().expect("TIME_UNITS is non-empty"));
    (word, divisor)
}

/// `secs` in the unit [`humanize_span`] would say it in: how many whole ones,
/// and the length of one.
pub(super) fn whole_units(secs: i64) -> (i64, i64) {
    let (_, unit) = time_bucket(secs);
    (secs / unit, unit)
}

/// `4h`, `6h12`, `45m`, `30s` — a tracked time or an estimate, exact to the
/// minute. The one spelling the card, `show`, the write echo, the dashboard
/// and the HTML report give these durations.
///
/// Exact, never rounded: a rounded unit turned 3h41 beside `est 4h` into
/// `tracked 4h of 4h`, the estimate apparently used up. No day unit: an
/// estimate of two weeks reads `336h`.
#[must_use]
pub fn dur_compact(secs: i64) -> String {
    let s = secs.max(0);
    if s >= 3600 {
        let (h, m) = (s / 3600, (s % 3600) / 60);
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h{m:02}")
        }
    } else if s >= 60 {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

/// The same span written as prose: `45 seconds`, `1 hour`, `3 days`. Feeds the
/// `… ago` / `in …` sentence, where `3d ago` would read as a typo.
pub(super) fn humanize_span(secs: i64) -> String {
    let (word, divisor) = time_bucket(secs);
    plural(round_div(secs, divisor), word)
}

/// `1 hour` / `2 hours`. English only, and only for the four units above.
fn plural(n: i64, unit: &str) -> String {
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// `secs / unit`, rounded to nearest rather than toward zero. Both arguments are
/// non-negative here — `humanize_ago` takes the absolute value before calling.
///
/// Divide first, then decide on the remainder. The obvious spelling,
/// `(secs + unit / 2) / unit`, overflows for `secs` near `i64::MAX` — and it did:
/// an `estimate` of `PT9223372036854775807S`, which the store's own validator
/// accepts, panicked here in debug and printed `-106751991167300d` in the release
/// profile the binaries actually ship as. This form cannot overflow for any
/// non-negative input: `q` is no larger than `secs`, and `rem` is bounded by
/// `unit`, which is at most 86_400.
///
/// Checked arithmetic with a fallback was the other option and is worse. It would
/// leave a "what do we print when it overflows" question live forever, on a path
/// whose whole contract (markdown.rs's module doc, DESIGN.md D49) is that
/// presentation may not fail.
pub(super) fn round_div(secs: i64, unit: i64) -> i64 {
    let q = secs / unit;
    let rem = secs % unit;
    if rem * 2 >= unit {
        q + 1
    } else {
        q
    }
}

/// A duration on the card, ALWAYS [`dur_compact`] — `3h41`, never
/// `PT3H41M (4h)` — whatever `opts.time` says.
///
/// D146: the table is read by a model and the card is read by a PERSON,
/// in a document. `fmt_duration`'s `TimeFormat` exists for the table's reader,
/// who wants the machine spelling beside the human one; the card's reader
/// wants a duration they can compare at a glance — an estimate against a
/// tracked time, one task against the next — so the card spells it the way
/// every other human surface does. Unparseable input falls back to the raw
/// string, as [`fmt_duration`] does.
pub(super) fn card_duration(iso: &str) -> String {
    crate::datetime::duration_secs(iso).map_or_else(|| iso.to_string(), dur_compact)
}

/// A date somebody set on the card, in the form its `opts.time` calls for — but never
/// the clock: `Both` prints the calendar DATE here beside the relative phrase, not
/// the full timestamp [`fmt_instant`] would.
///
/// D146: a card pasted into a chat or a pull request is read by people on other
/// clocks, for whom a time without its zone is wrong. The relative phrase already
/// says "when" in words that need no zone.
///
/// `Iso` and `Relative` are unchanged from [`fmt_instant`]: `Iso` is the exact
/// stored string, kept so the goldens that pin it stay deterministic, and
/// `Relative` was already clock-free. Unparseable input falls back to the raw
/// string, as [`fmt_instant`] does.
pub(super) fn card_instant(iso: &str, opts: &DetailOpts) -> String {
    card_at(iso, opts, fmt_instant, deadline_date)
}

/// [`card_instant`] for when something happened, as [`fmt_stamp`] is.
pub(super) fn card_stamp(iso: &str, opts: &DetailOpts) -> String {
    card_at(iso, opts, fmt_stamp, local_date)
}

fn card_at(
    iso: &str,
    opts: &DetailOpts,
    fmt: fn(&str, &DetailOpts) -> String,
    day: fn(Timestamp) -> Date,
) -> String {
    let at = match iso.parse::<Timestamp>() {
        Ok(at) if opts.time == TimeFormat::Both => at,
        _ => return fmt(iso, opts),
    };
    let relative = DetailOpts {
        time: TimeFormat::Relative,
        now: opts.now,
    };
    format!("{} ({})", day(at), fmt(iso, &relative))
}
