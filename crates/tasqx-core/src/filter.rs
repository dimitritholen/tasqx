//! Filter DSL (DESIGN.md §5, §12-D8).
//!
//! Recursive-descent; case-insensitive keywords `and`/`or`. The grammar itself
//! is [`GRAMMAR`] — a `const`, not a comment, because the
//! `tasqx docs` guide had its own transcription of it and the two drifted: both
//! still said a tag took a bare word long after the parser took a quoted value,
//! and both used a `WORD` symbol neither defined. One copy cannot disagree with
//! itself, so the page now renders this string verbatim.
//!
//! Boolean `or` and parentheses grouping let you write
//! `(+api or +infra) and due.before:2026-07-17T00:00:00Z`. Implicit AND by
//! space is preserved. Per §12-D8 the grammar deliberately stops here: no
//! arithmetic, computed expressions, or subqueries.
//!
//! **Grouping is bounded**: more than `MAX_NESTING` open `(` is a parse
//! error, on the same terms as an unclosed `(` or a stray `)`. Unbounded here
//! did not mean "generous", it meant a filter string could abort the process —
//! see that constant.
//!
//! **A value may be double-quoted**, which is the only way to name a project
//! containing a space: `project:"Home Renovation"`. (A tag cannot contain one
//! since D172; a `+`/`-` value is lowercased to match the stored form.) The
//! rule is the shell's, so it is one rule and not a table: inside quotes,
//! whitespace and `(`/`)` are ordinary characters and `and`/`or` are ordinary
//! words; `\"` is a literal quote and `\\` a literal backslash. Quotes may cover
//! part of a token, which keeps the predicate prefix outside them where a reader
//! expects it. Quoting affects word *splitting* only — `"project:x"` is still
//! the project predicate, exactly as `"echo"` is still echo in a shell.
//!
//! Without this a value with a space was not expressible at all, and — worse —
//! `project:Home Renovation` had a *meaning*: it silently became `project:Home`
//! AND a stray token, which before D27 matched everything and after it errored.
//! The same hole made a project named `a (b)` break the grouping.
//!
//! Callers composing a filter from a value they did not write must go through
//! [`quote`] rather than interpolating; see its docs.
//!
//! Evaluation is done in Rust against each candidate row (not compiled to SQL)
//! so that: (a) `due.before/after` compare as **instants** — RFC3339 strings are
//! parsed to timestamps and compared, never lexicographically (offsets differ);
//! and (b) the boolean/grouping tree is trivial to evaluate. Which rows are
//! candidates is narrowed before that, from the tree: `task.list` leaves
//! unread the statuses `Filter::can_match_status` rules out (D268).
//!
//! **An unrecognised token is an error, not an always-true term.** It used to
//! be the latter, "to keep the surface forgiving" — but a filter's whole job is
//! to narrow, so a token that matches everything makes a typo *widen* the
//! result set and present the wrong answer as the right one. `tasqx list onzin`
//! returned every task; `tasqx report onzin` silently grouped by project. The
//! JSON API already rejected the equivalent `group_by`, so the two surfaces
//! disagreed about the same input. This follows §12-D23's precedent, where an
//! unknown `--project` became an error for the same reason: on a *read* path
//! nothing is lost by refusing, while a silent wrong answer is unfalsifiable.
//!
//! **The split about values, refined.** The original rule was "an unknown value
//! just fails to match, because values are data and the set of valid ones is a
//! runtime question". Half of that is true, and the half that is not was doing
//! real damage. The rule now turns on whether the vocabulary is closed:
//!
//! * A value from a **closed, compile-time** set is refused, naming it and the
//!   accepted set. `status:` is such a value — [`Status::ALL`] is five variants
//!   fixed at compile time, no more of a runtime question than the token grammar
//!   itself — and so is a date bound, which has its own closed grammar.
//! * A value from an **open, runtime** set (a project name, a tag) still simply
//!   does not match, because there the set genuinely is a runtime question, and
//!   the write path already refuses an unknown project (D23) so a filter naming
//!   one is not hiding an answer the store had.
//!
//! `status:pendign` printing `No tasks.` at exit 0 was the last closed
//! vocabulary in the tool answering a typo with silence: `parse_sort` refuses an
//! unknown sort key, `Status::parse` refuses on `task.modify` and `store.import`,
//! `Priority::parse` beside it — so the *same string* was a `bad_request` when
//! written and a confident empty table when read. Worse than either alone is the
//! pair: "no tasks are pending" and "you misspelled pending" are different facts
//! and the tool printed one sentence for both.
//!
//! **A date bound belongs on the closed side for the same reason.**
//! `due.before:`/`due.after:` take whatever [`crate::datetime::parse_when`]
//! takes — the same parser `due:` writes through — so `due.before:tomorrow`,
//! `friday`, `2026-07-25`, `in 3 days` and `eom` all work, and an unreadable one
//! is refused by name. It used to be strict RFC3339 and nothing else, which made
//! "what is due soon" — the primary query of a task manager — answer `No tasks`
//! at exit 0 for five of the six spellings the tool prints in its OWN error
//! message when a date fails to parse. `due.before:tomorow` is not a date at
//! all, and answering it with the same silence `due IS NULL` earns is the D27
//! collapse one layer down — as `status:pendign` was, one predicate over.
//!
//! `completed.before:`/`completed.after:` are that same pair on the completion
//! instant, taking the same parser and refusing on the same terms. They exist
//! because the field did: every closed task stores when it closed, `task.get`
//! returns it, DESIGN.md presents `completed.after:-7d` as the query behind the
//! weekly report — and the parser answered it `unknown filter token`. "What did
//! I finish this week" is the only question the field is for, and it was the
//! one question the filter could not be asked.
//!
//! **The bound is resolved once, at parse time, into a [`Timestamp`].** Two
//! reasons, and only the first is about speed: the filter is evaluated per row,
//! so a bound re-read at match time could let `tomorrow` shift across midnight
//! mid-query and answer two identical rows differently. And once `Pred` holds an
//! instant rather than a string, "the caller's bound was unreadable" is not a
//! state `matches` can be in — which is why `parse` takes a `now`. It is a
//! parameter, never `Timestamp::now()`, for the reason [`crate::datetime`]
//! states: no hidden clock in logic that has to be testable.

use jiff::Timestamp;

use crate::datetime::{self, parse_ts};
use crate::types::{Priority, Status};

mod error;
mod grammar;
mod matching;
mod overdue;
mod parsed;
mod parser;
mod predicate;
#[cfg(test)]
mod tests;
mod tree;
mod words;

pub use error::FilterError;
pub use grammar::{
    Vocabulary, CLAIM_KEYWORDS, GRAMMAR, KEYWORDS, OPERATORS, STALLED_KEYWORDS, VALUE_PREFIXES,
};
pub use matching::{ClaimCtx, MatchCtx};
pub use overdue::{is_overdue, overdue_at};
pub use parsed::Filter;
pub use predicate::bare_words;
pub use tree::Pred;
pub use words::{from_argv, quote, split_words, Word};
