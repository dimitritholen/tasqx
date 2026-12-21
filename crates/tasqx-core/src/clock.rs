//! The engine's one wall-clock read, and the pin that makes a run repeatable.
//!
//! Every "what time is it" in `tasqx-core` comes through [`now`] — the stamps
//! `datetime::now` writes, the instant urgency is scored at, the reference a
//! relative filter resolves against, the daemon's event and reminder clocks —
//! and every time-ordered id through [`uuid_v7`], because a UUIDv7 is a clock
//! read wearing an id's clothes. The workspace `clippy.toml` forbids
//! `jiff::Timestamp::now`, `jiff::Zoned::now`, `uuid::Uuid::now_v7` and
//! `uuid::Uuid::new_v7` everywhere else (`clippy::disallowed_methods`, allowed
//! only on [`now`] and the mint behind [`uuid_v7`]), because the value of a single door is exactly that nothing
//! walks around it.
//!
//! # `TASQX_NOW`
//!
//! Set `TASQX_NOW` to an RFC 3339 instant (`2026-09-16T09:00:00Z`, or any
//! offset spelling jiff accepts) and [`now`] answers that instead of the clock.
//! It exists so the documentation pipeline can render its screens reproducibly:
//! a captured `list`, `agenda`, `why`, `chart` or write echo prints `due
//! tomorrow`, `3d`, `created today`, a burndown window and an urgency score, so
//! the same store rendered on two days produces two different files and the
//! drift job that keeps the pictures honest would fire on every calendar day
//! rather than on a real change.
//!
//! **The pin reaches the store, on purpose.** A capture that writes — `add`,
//! `start`, `done`, `annotate`, all of which the manifest captures — stamps
//! `created`, `completed` and `active_since` through `datetime::now`. Left on the
//! wall clock while the render stands on a pinned day in the past, a task added
//! during capture is spelled "created in 15 days" and its `tracked` interval
//! runs backwards. Half a pin is not a pin.
//!
//! **Which makes it a hazard, so it is validated and visible.** A stray
//! `TASQX_NOW` in somebody's shell would backdate real work. Four things stand
//! against that: the CLI validates the variable once at the top of `run`, before
//! argv is parsed and before any store is opened, and exits 2 on anything
//! unparsable (`tasqx-cli/src/clock.rs`); `tasqx about` states the pin beside
//! the store and the build, so the tool that answers "which store am I on"
//! answers "which clock" too; a pinned process never talks to a daemon, and
//! `tasqx daemon`/`tasqx watch` refuse to start pinned, so one instant can never
//! be half of a two-process command; and the variable is documented only as a
//! capture and testing hook — in this module, in `CONTRIBUTING.md` and in
//! DESIGN.md D149 — never as a setting or on a user page.
//!
//! Here an unparsable value falls back to the wall clock rather than being an
//! error. A library cannot exit a process it does not own, and every process
//! that reaches this engine — the one-shot CLI, `api`, `mcp serve`, `daemon`,
//! `watch` — enters through `tasqx-cli`, which refuses the bad value first. The
//! fallback is the unreachable branch's safest answer, not a second policy.

use jiff::Timestamp;

/// The reference instant: `TASQX_NOW` when it is set and parsable, the wall
/// clock otherwise.
///
/// The environment is read on every call rather than once into a `OnceLock`: a
/// long-lived daemon reads the clock per event, and a cached wall-clock reading
/// would stamp every event of a day-long process with the second it started.
#[allow(clippy::disallowed_methods)]
pub fn now() -> Timestamp {
    match pin_from_env() {
        Ok(Some(pin)) => pin,
        // The one wall-clock read in the workspace.
        _ => Timestamp::now(),
    }
}

/// A UUIDv7 whose embedded time is [`now`]'s — the id half of every row this
/// engine mints, and the ONLY way to mint one.
///
/// **A v7 id is a clock read.** `Uuid::now_v7()` takes the wall clock, so under
/// a pin an event's `id` and its `ts` came from two different clocks, and the
/// two disagree by however far the pin is from today. `event_id_floor` derives
/// the `event.list {from}` bound from a `ts` instant and compares it against
/// `id`, on the D59 rule that `id` is the only column that can carry an order
/// — so a pin ahead of real time puts every freshly written event BELOW the
/// floor, and a bounded read drops rows that exist: history, charts and the
/// exports built on that bound all quietly lose the newest events. The
/// one-second margin `event_id_floor` carries is sized for a millisecond tick
/// between two reads, not for a clock disagreement measured in months.
///
/// **An id is above every id this process made before it** (D338), on any
/// thread, also when two share a millisecond or the clock stepped back between
/// them by up to a second, counted from the last id given, so small steps
/// back add up. A clock further back than that starts the ids
/// again from the time it reads, so a clock that was years ahead does not date
/// every later id in the future; that step may reorder ids within the process.
/// Pinned and unpinned ids come from one source. Another process has a source
/// of its own: between processes the order follows the clock.
pub fn uuid_v7() -> uuid::Uuid {
    uuid_v7_and_now().0
}

/// [`uuid_v7`] and the instant the clock read for it, which the id carries
/// unless it is held up to a second ahead (D338). An event stores this instant
/// as its `ts`, so its `id` and `ts` come from one reading and a clock that
/// moves between two reads cannot put the row outside its own `from` window.
pub fn uuid_v7_and_now() -> (uuid::Uuid, Timestamp) {
    static IDS: std::sync::Mutex<IdSource> = std::sync::Mutex::new(IdSource::new());
    v7_at(&IDS, now)
}

/// How far back, in milliseconds, the clock may step while ids keep climbing
/// (D338), measured from the last id this source gave, so small steps that add
/// up past it reset too. One second: the replay of the CI failure steps back
/// 1 ms, a time sync steps by a fraction of a second, and it is the margin `storage::event_id_floor` already allows
/// between an event's `id` and its `ts`.
const HOLD_MILLIS: u64 = 1_000;

/// The one source of ids: `uuid`'s counter, and the highest millisecond it has
/// given, which `uuid` does not let us read or bound.
#[derive(Debug)]
struct IdSource {
    context: uuid::ContextV7,
    last_millis: u64,
}

impl IdSource {
    const fn new() -> Self {
        IdSource {
            context: uuid::ContextV7::new(),
            last_millis: 0,
        }
    }
}

/// The next id of `ids`, and the instant `clock` read for it, split out so a
/// test can set the clock and use a source of its own.
///
/// The clock is read under the lock, so the reading that decides a reset is
/// never older than the last id: a thread paused between reading the clock and
/// minting cannot take an old reading for a step back. A reading at or below
/// the last millisecond, by at most [`HOLD_MILLIS`], keeps that millisecond
/// and moves the counter up by one. A reading further back gets a fresh counter
/// at the time it reads.
#[allow(clippy::disallowed_methods)]
fn v7_at(
    ids: &std::sync::Mutex<IdSource>,
    clock: impl FnOnce() -> Timestamp,
) -> (uuid::Uuid, Timestamp) {
    let mut ids = ids
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let at = clock();
    // Saturating rather than panicking: a pin before 1970 is nonsense, but
    // minting an id is not where nonsense should abort a write.
    let seconds = u64::try_from(at.as_second()).unwrap_or(0);
    let subsec_nanos = u32::try_from(at.subsec_nanosecond()).unwrap_or(0);
    if unix_millis(seconds, subsec_nanos) + HOLD_MILLIS < ids.last_millis {
        ids.context = uuid::ContextV7::new();
    }
    let ts = uuid::Timestamp::from_unix(&ids.context, seconds, subsec_nanos);
    let (seconds, subsec_nanos) = ts.to_unix();
    ids.last_millis = unix_millis(seconds, subsec_nanos);
    (uuid::Uuid::new_v7(ts), at)
}

fn unix_millis(seconds: u64, subsec_nanos: u32) -> u64 {
    seconds
        .saturating_mul(1_000)
        .saturating_add(u64::from(subsec_nanos / 1_000_000))
}

/// `TASQX_NOW` as this process sees it — the validation door the CLI calls
/// before it trusts [`now`].
///
/// `Ok(None)` means "no pin, use the clock", and only an ABSENT variable means
/// that. A value that is not valid Unicode is an error rather than a shrug:
/// `std::env::var(..).ok()` folds `VarError::NotUnicode` into `None`, so a pin
/// mistyped into a byte string fell through to the wall clock with nothing
/// said — the one outcome this door exists to prevent, and on Unix any byte
/// sequence can reach it. The message is the same one an unparsable value gets,
/// because to a reader they are the same mistake; the value is spelled back
/// lossily, since a message about unreadable bytes has to print them somehow.
pub fn pin_from_env() -> Result<Option<Timestamp>, String> {
    match std::env::var("TASQX_NOW") {
        Ok(value) => pinned(Some(&value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(raw)) => Err(format!(
            "tasqx: TASQX_NOW is not an RFC 3339 instant: {}",
            raw.to_string_lossy()
        )),
    }
}

/// The parse behind [`now`], split out because the environment is
/// process-global: a test that set `TASQX_NOW` would be setting it for every
/// other test in the same binary, which run in parallel threads.
///
/// An unset variable and an empty or blank one are the same answer —
/// `TASQX_NOW=` is how a script clears it, and `$TASQX_DB` already treats empty
/// as unset — so the error is reserved for a value somebody meant.
pub fn pinned(raw: Option<&str>) -> Result<Option<Timestamp>, String> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<Timestamp>() {
        Ok(ts) => Ok(Some(ts)),
        Err(_) => Err(format!(
            "tasqx: TASQX_NOW is not an RFC 3339 instant: {value}"
        )),
    }
}

#[cfg(test)]
mod tests;
