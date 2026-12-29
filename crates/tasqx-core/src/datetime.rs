//! Natural-language date parsing and shared time/duration helpers (DESIGN.md §5:
//! "forgiving by default", `jiff`-parsed dates). One pure function turns a human
//! date expression plus an explicit reference instant into an RFC3339 timestamp,
//! or a `bad_request`.
//!
//! [`parse_when`] never reads the wall clock: the caller passes `now` (the CLI
//! passes the real [`now`], tests pass a fixed anchor). It reads the machine's
//! zone for two things: which date is *today* (D377), so that `tomorrow` typed
//! just after midnight is the day after the one on the wall, and which instant a
//! CLOCK TIME with no offset of its own is (D382): `due:17:00` is five in the
//! afternoon where it is typed, and every surface for a person shows it so. A
//! DATE with no time is midnight UTC of that date on every machine (D53). An
//! offset written out (`2026-07-20T17:00:00+02:00`, `…Z`) keeps its meaning.
//! When a stored date begins and ends on the clock here is [`local_day`]'s.
//!
//! **Period-end keywords are the exception:** `today`, `eod` / `end of day`,
//! `eow` / `end of week`, `eom` / `end of month` and `eoy` / `end of year` name
//! a whole period rather than the instant it starts, so with no trailing time
//! they resolve to that period's **last second** (`23:59:59`), not midnight —
//! `due:today` typed at noon must not already be overdue. A literal day
//! reference (`tomorrow`, `friday`, an absolute date) still resolves to
//! midnight, the store's spelling of a date without a time (D53).
//!
//! Accepted forms (all case-insensitive):
//!  * absolute — `2026-07-20`, `2026-07-20T17:00`, `2026-07-20 17:00`, and any
//!    full RFC3339 (`2026-07-20T17:00:00+02:00`). A bare date is UTC midnight; a
//!    date **with** a time and no offset is on the clock here (see above);
//!  * relative words — `today`, `tomorrow`, `yesterday` (days of the local
//!    calendar, D377); `now`, which unlike the other three is a full INSTANT, not
//!    a day — `due.before:now` is the filter DSL's only overdue query, and
//!    aliasing it to midnight (as it used to) meant it could never see a task
//!    due earlier the same day (#144);
//!  * weekdays — `monday`..`sunday` / `mon`..`sun` (the next such weekday; today
//!    resolves to +7), or the last one in a bound on stamps, such as
//!    `completed.after:` and `since` (D387). `next <weekday>` is that weekday **in the following ISO
//!    week** (Monday to Sunday), and `next week` is that week's Monday (D214):
//!    on a Wednesday `friday` is in two days and `next friday` in nine. `this`
//!    and `last` are refused;
//!  * offsets — `in 3 days`, `in 2 weeks`, `in 1 month`, and the short `3d`,
//!    `2w`, `1mo`, `1y`, each optionally signed (`+3d`, `-1d` = yesterday);
//!  * `eod` / `end of day`, `eom` / `end of month`, `eow` / `end of week` (ISO
//!    week ends Sunday), `eoy` / `end of year` — see the period-end note above;
//!  * an optional trailing time on any of the above — `friday 17:00`,
//!    `tomorrow 9am`, `monday 5pm` — on the date the rest of the
//!    expression names. A bare time is the next one on the clock here;
//!  * an optional *leading* filler word — `at 6pm`, `on friday`, `by monday
//!    5pm`. Only leading fillers are ignored, so `at fridya` stays an error
//!    rather than quietly resolving to a date nobody asked for.

mod calendar;
mod clock_time;
mod duration;
mod duration_text;
mod instant;
pub mod local_day;
mod names;
mod when;

#[cfg(test)]
mod tests;

pub(crate) use calendar::moved_by;
pub(crate) use duration::{duration_if_positive, parse_signed_duration};
pub use duration::{duration_secs, parse_duration};
pub use duration_text::iso_duration;
pub(crate) use duration_text::{human_duration, signed_iso_duration};
pub(crate) use instant::{is_future_at, seconds_between};
pub use instant::{now, parse_ts};
pub use names::month_abbrev;
pub(crate) use names::{weekday, weekday_abbr, weekday_name};
pub(crate) use when::parse_due_bound;
pub use when::{has_sign, parse_moment, parse_when, DueBound, Side};
