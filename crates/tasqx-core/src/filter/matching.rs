//! Whether one task row satisfies a parsed expression.

use super::tree::Expr;
use super::*;
use crate::datetime::local_day::{clock::as_moment, clock_instant, deadline_date, whole_day};
use crate::datetime::DueBound;

/// The fields a predicate is evaluated against.
pub struct MatchCtx<'a> {
    /// The row's status as the typed enum, never a bare string. While this was
    /// `&str` the whole module compared status with `==` against hand-typed
    /// literals, so `Status` could not participate in its own matching rules and
    /// a renamed or added variant went unnoticed here.
    pub status: Status,
    /// The row's priority, `None` when it carries none — the same value
    /// `urgency::score_at` already reads, so `priority:` filters on exactly what
    /// every other reader of this field sees.
    pub priority: Option<Priority>,
    /// The row's project name, `None` when it belongs to none.
    pub project: Option<&'a str>,
    /// Every tag on the row. Order is irrelevant; membership is the only
    /// question asked of it.
    pub tags: &'a [String],
    /// The row's `due` as stored (RFC3339). Still a string here because the
    /// BOUND is what had to become a `Timestamp` — the row side is parsed once
    /// per comparison and a task with no due date simply satisfies no bound.
    pub due: Option<&'a str>,
    /// The completion instant, `None` on anything not closed. `None` is a real
    /// answer here, not a missing one: a task that was never completed cannot
    /// satisfy any bound on when it was, which is the rule `due` already has
    /// for a task with no due date.
    pub completed: Option<&'a str>,
    /// Whether the row is an open task with at least one dependency not yet
    /// resolved — `done` or `cancelled` (DESIGN §3, D11, D145); a closed task
    /// is never blocked. Precomputed by the caller: it needs a join, and
    /// re-deriving it per predicate would run that join once for `@working`
    /// and again for `@blocked` in the same expression.
    pub blocked: bool,
    /// The row's title, which the title terms (D210) are substring-matched
    /// against, case-insensitively.
    pub title: &'a str,
}

/// D236: the claim facts a filter is evaluated with, beside [`MatchCtx`].
///
/// A struct of its own rather than two more [`MatchCtx`] fields, because that
/// one is exhaustively constructible by every caller of this crate, and a
/// field added to it breaks each of them (`cargo semver-checks`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ClaimCtx<'a> {
    /// The holder of a LIVE claim on the row, `None` when there is none or it
    /// has expired. Liveness is decided by whoever builds this.
    pub claimed_by: Option<&'a str>,
}

/// One row as the tree reads it: its own fields, and the facts beside them.
pub(super) struct Row<'a> {
    pub(super) ctx: &'a MatchCtx<'a>,
    pub(super) claims: ClaimCtx<'a>,
    /// No progress for longer than the setting (D359).
    pub(super) stalled: bool,
}

pub(super) fn eval(e: &Expr, row: &Row, shelved: &[String]) -> bool {
    let ctx = row.ctx;
    match e {
        Expr::And(v) => v.iter().all(|x| eval(x, row, shelved)),
        Expr::Or(v) => v.iter().any(|x| eval(x, row, shelved)),
        Expr::Pred(Pred::Working)
            if ctx.project.is_some_and(|p| shelved.iter().any(|s| s == p)) =>
        {
            false
        }
        Expr::Pred(p) => eval_pred(p, ctx),
        // A closed task holds no claim (D236), whatever a row says.
        Expr::Claimed => row.claims.claimed_by.is_some() && !ctx.status.is_terminal(),
        Expr::Stalled => row.stalled && ctx.status == Status::Active,
    }
}

fn eval_pred(p: &Pred, ctx: &MatchCtx) -> bool {
    match p {
        Pred::Always | Pred::AnyStatus => true,
        Pred::Title(t) => ctx.title.to_lowercase().contains(t.as_str()),
        // A plain enum comparison: an unreadable value never reaches here,
        // because `predicate()` refused it at parse time.
        Pred::Status(s) => *s == ctx.status,
        // No priority never satisfies a `priority:` bound, the same rule an
        // undated task has for `due.before:`/`due.after:` — there is no value to
        // compare, so it is not "H" and it is not "not H" either.
        Pred::Priority(p) => ctx.priority == Some(*p),
        Pred::Project(pr) => ctx.project == Some(pr.as_str()),
        Pred::TagInclude(t) => ctx.tags.iter().any(|x| x == t),
        Pred::TagExclude(t) => !ctx.tags.iter().any(|x| x == t),
        Pred::Working => matches!(ctx.status, Status::Pending | Status::Active) && !ctx.blocked,
        // D238: a proposal waits in triage, never under @blocked.
        Pred::Blocked => ctx.blocked && ctx.status != Status::Triage,
        Pred::DueBefore(bound) => due_cmp(ctx.due, *bound, true),
        Pred::DueAfter(bound) => due_cmp(ctx.due, *bound, false),
        Pred::CompletedBefore(bound) => instant_cmp(ctx.completed, *bound, true),
        Pred::CompletedAfter(bound) => instant_cmp(ctx.completed, *bound, false),
    }
}

/// [`instant_cmp`] for a deadline, which may be a date without a time. Against a day
/// the dates are compared, each as the reader has it, so a deadline with a time is on
/// its own local day (D387). On the day itself, one with a time is after its start.
fn due_cmp(due: Option<&str>, bound: DueBound, before: bool) -> bool {
    let Some(due) = due.and_then(parse_ts) else {
        return false;
    };
    let date = deadline_date(due);
    match (bound, before) {
        (DueBound::Day(day), true) => date < day,
        (DueBound::Day(day), false) => date > day || (date == day && whole_day(due).is_none()),
        (DueBound::EndOf(day), true) => date <= day,
        (DueBound::EndOf(day), false) => date > day,
        // Against a clock a date begins, or ends, with the local day (D377).
        (DueBound::Moment(at), _) if whole_day(due).is_some() => {
            is_past(clock_instant(due), at, before)
        }
        // The mark a stored time can carry (D382) must not put it after itself.
        (DueBound::Moment(at), _) => is_past(due, as_moment(at), before),
    }
}

/// Compare one of a task's date fields against an already-resolved bound as
/// instants. `before=true` => field < bound; else field > bound.
///
/// Shared by the `due.` and `completed.` pairs rather than duplicated per
/// field, so a boundary case cannot be answered two ways.
///
/// Exactly ONE `false`-without-comparing remains, and it means one thing: the
/// task has no readable value in that field, so no date bound can select it —
/// an uncompleted task is outside every `completed.` bound, which is the same
/// rule an undated task has always had for `due.`. The bound side
/// used to share that answer — a caller's typo and a task with no due date were
/// the same `return false` — which is the collapse D27 rules out for a filter
/// token, here applied to a bound value. It is gone by construction rather than
/// by care: `bound` is a `Timestamp`, so there is nothing left to fail.
fn instant_cmp(field: Option<&str>, bound: Timestamp, before: bool) -> bool {
    let Some(d) = field.and_then(parse_ts) else {
        return false;
    };
    is_past(d, bound, before)
}

fn is_past(at: Timestamp, bound: Timestamp, before: bool) -> bool {
    if before {
        at < bound
    } else {
        at > bound
    }
}
