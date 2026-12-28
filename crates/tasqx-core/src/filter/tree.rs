//! The parsed expression: its leaves and how they join.

use super::*;
use crate::datetime::DueBound;

/// A single leaf predicate.
#[derive(Debug, Clone, PartialEq)]
pub enum Pred {
    /// `status:VALUE`, with VALUE already resolved to the enum. A [`Status`] and
    /// not a `String` on purpose, for the reason `DueBefore` holds a `Timestamp`:
    /// while it was a string, `eval_pred` reparsed it per row and answered a typo
    /// with the same "no" that a genuinely non-matching row earns. Holding the
    /// variant makes "the caller named a status that does not exist" a state
    /// `matches` cannot be in — the refusal is structural, not a validation call
    /// somebody has to remember.
    Status(Status),
    /// `priority:VALUE`, with VALUE already resolved to the enum through
    /// [`Priority::parse`] — the same forgiving parser `task.add`/`task.modify`
    /// use, so `priority:H`, `priority:high` and `priority:HIGH` all work and a
    /// caller cannot type a spelling the write side accepts and the filter
    /// refuses. A [`Priority`] and not a `String` for the reason [`Pred::Status`]
    /// gives: it is a closed, compile-time set (D34), so holding the variant
    /// makes an unreadable value unrepresentable rather than a validation call
    /// `eval_pred` would have to remember to make per row.
    Priority(Priority),
    /// `project:VALUE`, and deliberately still a `String`. A project name is an
    /// **open, runtime** vocabulary, so an unknown one legitimately matches no
    /// row rather than being refused — see the split in the comment on `filter.rs`.
    Project(String),
    /// `+VALUE` — the row must carry this tag. A `String` for the same reason
    /// `Project` is: tags are an open runtime vocabulary.
    TagInclude(String),
    /// `-VALUE` — the row must NOT carry this tag.
    TagExclude(String),
    /// `due.before:VALUE`, with VALUE already resolved against the query's
    /// `now`. A [`DueBound`] and not a `String` on purpose: while it was a
    /// string, `instant_cmp` had to reparse it per row and spelled "unreadable
    /// bound" with the same `false` as "this task has no due date". Holding the
    /// instant makes the first of those unrepresentable — the only way to build
    /// this variant is through a parse that already succeeded.
    DueBefore(DueBound),
    /// `due.after:VALUE`, the other side of the same bound and holding a
    /// [`DueBound`] for the same reason as [`Pred::DueBefore`].
    DueAfter(DueBound),
    /// `completed.before:VALUE` / `completed.after:VALUE`, resolved exactly as
    /// the `due` pair is and holding a `Timestamp` for the same reason (D33).
    ///
    /// DESIGN.md advertised `completed.after:-7d` as the query behind the
    /// weekly report while the parser answered `unknown filter token` — the
    /// completion instant was stored on every closed task and returned by the
    /// API, and there was no way to ask about it. Answering "what did I finish
    /// this week" is the field's only purpose.
    CompletedBefore(Timestamp),
    /// `completed.after:VALUE` — the bound the weekly report is built on.
    CompletedAfter(Timestamp),
    /// `@working`: pending|active AND not blocked.
    Working,
    /// The blocked flag: an open task with >=1 dependency not yet resolved —
    /// `done` or `cancelled` (DESIGN §3, D11, D145); a closed task is never
    /// blocked.
    Blocked,
    /// `status:any` / `status:all` (D210): no restriction on status, done and
    /// cancelled included. Not [`Pred::Always`], so [`Filter::constrains_status`]
    /// can see the caller named a status and let the report and agenda defaults
    /// step aside.
    AnyStatus,
    /// A title term (D210): the text, already lowercased, must be a substring of
    /// the lowercased [`MatchCtx::title`]. A bare word, a quoted phrase and
    /// `title:VALUE` all land here. Matching is in memory, so `%` and `_` are
    /// ordinary characters; there is no SQL `LIKE` to escape for.
    Title(String),
    /// Always matches. Reachable from exactly one place: the empty filter,
    /// meaning the caller asked for no filtering. It is deliberately NOT what
    /// an unrecognised token maps to any more — that is an error.
    Always,
}

/// The parsed filter expression tree, as the grammar describes it.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Expr {
    /// Every child must match. Juxtaposition builds this as well as the literal
    /// `and` keyword; it binds TIGHTER than `Or`, which is the precedence a
    /// mutation sweep found inverted here once already.
    And(Vec<Expr>),
    /// At least one child must match.
    Or(Vec<Expr>),
    /// A leaf.
    Pred(Pred),
    /// `@claimed`: under a live claim, whoever holds it, on an open task.
    Claimed,
    /// `@stalled`: active, and its log silent for longer than the setting (D359).
    Stalled,
}
