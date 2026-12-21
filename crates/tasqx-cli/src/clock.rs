//! The CLI's door onto the clock: validation, and then [`tasqx_core::clock`],
//! which is where the clock itself lives.
//!
//! Every "what time is it" in `tasqx-cli` comes through [`now`], which delegates
//! to [`tasqx_core::clock::now`]. The workspace `clippy.toml` forbids
//! `jiff::Timestamp::now`, `jiff::Zoned::now` and `uuid::Uuid::now_v7`
//! everywhere outside [`tasqx_core::clock`], so the workspace has one clock.
//!
//! # `TASQX_NOW`
//!
//! Set `TASQX_NOW` to an RFC 3339 instant (`2026-09-16T09:00:00Z`, or any offset
//! spelling jiff accepts) and every instant this process reads is that one: the
//! dates the CLI spells, the stamps the engine writes, the instant urgency is
//! scored at. It exists so the documentation pipeline can render its screens
//! reproducibly — a captured `list`, `agenda`, `why`, `chart` or write echo
//! prints `due tomorrow`, `3d`, `created today`, a burndown window and an
//! urgency score, so the same store rendered on two different days produces two
//! different files and a drift job comparing them would fire on every calendar
//! day rather than on a real change. `scripts/demo-store.py` reads the same
//! variable, so the store's dates and the render's reference instant come from
//! one pinned day.
//!
//! It is a testing and capture hook, not a user feature: it is documented here,
//! in [`tasqx_core::clock`] and in `CONTRIBUTING.md`, and deliberately not in
//! `tasqx docs`, the wiki or the guides. Nobody tracking real work wants their
//! overdue tasks frozen — and because the pin reaches the store too (DESIGN.md
//! D149), `tasqx about` states it beside the store and the build whenever it is
//! set.
//!
//! **This is the door that validates**, and it validates ONCE, at the top of
//! [`crate::run`], before argv is parsed and before anything opens a store. The
//! engine cannot exit a process it does not own, so it falls back to the wall
//! clock on a value it cannot read; [`validate`] is what makes that branch
//! unreachable from a real run.

/// Refuse a `TASQX_NOW` nobody can read, before the command does anything.
///
/// Called first in [`crate::run`], so it covers every path — `add`, `about`,
/// `docs`, `completions`, `daemon`, `api`, `mcp serve` — and not merely the
/// ones that happen to ask what time it is. It has to be that early because
/// the alternative is worse than a late error: `add` resolves its dates
/// through [`now`] but the ENGINE stamps and commits the row, so a malformed
/// pin used to write a task with a wall-clock `created` and only then exit 2
/// while rendering. A refusal that lands after the write is not a refusal.
/// Exit 2 is the CLI's `bad_request` code (DESIGN.md §4).
///
/// Deliberately after `complete::intercept`, which is still the first
/// statement of `run` and still a single environment lookup on the ordinary
/// path: a Tab press is not a command, writes nothing, and printing a refusal
/// into somebody's shell completion is not how a broken environment should be
/// reported. Its candidates fall back to the wall clock, like any other reader.
pub fn validate() {
    if let Err(msg) = tasqx_core::clock::pin_from_env() {
        eprintln!("{msg}");
        std::process::exit(2);
    }
}

/// Refuse to run a long-lived server on a pinned clock.
///
/// `tasqx daemon` and `tasqx watch` are the two commands that outlive one
/// capture, and each reads `TASQX_NOW` from its OWN environment: a daemon
/// started unpinned (or pinned to another instant) would stamp and score with
/// its clock while the client parsed and rendered with a different one, and
/// nothing on the wire carries a pin to compare. The honest fix is not to
/// compare pins across processes — that is machinery for a case nobody should
/// be in — but to say no: the pin is a capture hook, and a capture is one-shot.
/// [`crate::backend::open_backend`] closes the other half by running in-process
/// whenever a pin is set, so a pinned one-shot command cannot be answered by
/// somebody else's daemon either.
pub fn refuse_to_serve_a_pin() {
    if pin().is_some() {
        eprintln!(
            "tasqx: TASQX_NOW cannot be served through a daemon; \
             run one-shot commands with the pin instead"
        );
        std::process::exit(2);
    }
}

/// The reference instant: `TASQX_NOW` when it is set, the wall clock otherwise.
///
/// Infallible, because [`validate`] has already run: a value this cannot read
/// never reaches here from the binary, and the engine's fallback answers for
/// the unit tests that call it directly.
///
/// The environment is read on every call rather than once into a `OnceLock`:
/// the dashboard re-reads the clock on every tick and a cached wall-clock
/// reading would freeze a live screen.
pub fn now() -> jiff::Timestamp {
    tasqx_core::clock::now()
}

/// The pin as `tasqx about` reports it (D132's clock row) and as
/// [`refuse_to_serve_a_pin`] tests for it: `Some` only when `TASQX_NOW` names
/// an instant [`now`] would actually use, so the row never spells a value the
/// process is not running on — a malformed one exited at [`validate`], and an
/// unset or blank one is no pin at all.
pub fn pin() -> Option<jiff::Timestamp> {
    tasqx_core::clock::pin_from_env().ok().flatten()
}

#[cfg(test)]
mod tests {
    /// The parse itself belongs to the engine (`tasqx_core::clock::pinned`, and
    /// tested there); what this crate owns is that the value `about` reports is
    /// the value the clock would use, and that a bad one exits 2 — the latter
    /// driven through the real binary in `tests/regressions/clock_pin.rs`.
    #[test]
    fn the_reported_pin_is_the_instant_the_clock_would_use() {
        let want: jiff::Timestamp = "2026-09-16T09:00:00Z".parse().unwrap();
        assert_eq!(
            tasqx_core::clock::pinned(Some("2026-09-16T09:00:00Z")).unwrap(),
            Some(want)
        );
        assert_eq!(tasqx_core::clock::pinned(Some("  ")).unwrap(), None);
    }
}
