//! Recursive descent over the tokens: `or`, `and` and grouping.

use super::predicate::leaf;
use super::tree::Expr;
use super::words::Tok;
use super::*;

/// How many `(` groups may be open at once before the filter is refused.
///
/// This is not a taste limit, it is the only thing standing between a filter
/// string and `fatal runtime error: stack overflow`. The parser is recursive
/// descent, so each open group costs three stack frames — `parse_or` ->
/// `parse_and` -> `parse_term` -> `parse_or` — and a few thousand `(` in debug
/// (about fifty thousand in release, i.e. ~50 KB of input) walks off the end of
/// the thread stack. Rust turns that into SIGABRT, not a panic, so the daemon's
/// `catch_unwind` around dispatch cannot see it: one `task.list` kills the
/// process for every connected client, drops every `watch` stream and leaves
/// the unix socket behind, with no error ever reaching the caller. The daemon's
/// 1 MiB frame cap does not help, because the abort arrives an order of
/// magnitude below it.
///
/// The counter lives here rather than in the daemon's request validation
/// because the same input reaches the same parser through `--no-daemon` and
/// through `argv.rs`, which re-parses an offending token purely to build an
/// error message.
///
/// 64 is chosen to be unreachable by hand and by composition — `html.rs` wraps
/// a caller's filter in one further group — while staying two orders of
/// magnitude under the depth that hurts. Per D8 the grammar is not going to
/// grow expressions that nest deeper.
pub(super) const MAX_NESTING: u32 = 64;

pub(super) struct Parser {
    pub(super) toks: Vec<Tok>,
    pub(super) pos: usize,
    /// The reference instant every relative date bound in this filter resolves
    /// against. Carried on the parser, not read per predicate, so one query
    /// cannot resolve `tomorrow` twice and get two answers.
    pub(super) now: Timestamp,
    /// How many `(` groups are open at this point in the parse — a depth, not a
    /// total, so a flat run of sibling groups never approaches the cap. See
    /// [`MAX_NESTING`] for what it prevents.
    pub(super) depth: u32,
}

impl Parser {
    pub(super) fn peek(&self) -> Option<&str> {
        self.toks.get(self.pos).map(|t| t.text.as_str())
    }

    fn is_kw(&self, kw: &str) -> bool {
        self.toks
            .get(self.pos)
            .is_some_and(|t| !t.quoted && t.text.eq_ignore_ascii_case(kw))
    }

    /// An *unquoted* token equal to `s` — i.e. `s` used as punctuation. A quoted
    /// `")"` is a value that happens to look like punctuation and must stay one.
    fn is_sym(&self, s: &str) -> bool {
        self.toks
            .get(self.pos)
            .is_some_and(|t| !t.quoted && t.text == s)
    }

    pub(super) fn parse_or(&mut self) -> Result<Expr, FilterError> {
        let mut parts = vec![self.parse_and()?];
        while self.is_kw("or") {
            self.pos += 1; // consume 'or'
            parts.push(self.parse_and()?);
        }
        if parts.len() == 1 {
            Ok(parts.pop().unwrap())
        } else {
            Ok(Expr::Or(parts))
        }
    }

    fn parse_and(&mut self) -> Result<Expr, FilterError> {
        // #229 item 12: `and` used to be a word this loop SKIPPED regardless
        // of position — so `+pr and` (nothing after it), `and +pr` (nothing
        // before it), and `+pr and or +review` (the `and`'s operand slot
        // swallowed by the `or` right after it) all parsed as though `and`
        // had never been typed, silently widening the result exactly the way
        // a dangling `or` — already refused — would. `parse_and_operand`
        // makes a missing operand on EITHER side of `and` the same
        // `"expected a filter term"` a dangling `or` already produces.
        let mut parts = vec![self.parse_and_operand()?];
        loop {
            if self.peek().is_none() || self.is_sym(")") || self.is_kw("or") {
                break;
            }
            if self.is_kw("and") {
                self.pos += 1; // consume the explicit operator; an operand MUST follow
            }
            parts.push(self.parse_and_operand()?);
        }
        if parts.len() == 1 {
            Ok(parts.pop().unwrap())
        } else {
            Ok(Expr::And(parts))
        }
    }

    /// One operand of an `and_expr`. Refuses to start on `and`/`or`/`)`/
    /// end-of-input — rather than falling into [`Self::parse_term`], which
    /// indexes `self.toks[self.pos]` unconditionally and would panic on an
    /// empty tail — so every "nothing here" case this grammar can reach
    /// (a dangling `and`, a leading `and`, an empty group `()`, a bare `or`)
    /// answers with the one message, `"expected a filter term"`.
    fn parse_and_operand(&mut self) -> Result<Expr, FilterError> {
        if self.peek().is_none() || self.is_sym(")") || self.is_kw("or") || self.is_kw("and") {
            return Err(FilterError::ExpectedTerm);
        }
        self.parse_term()
    }

    fn parse_term(&mut self) -> Result<Expr, FilterError> {
        if self.is_sym("(") {
            self.pos += 1; // consume '('
                           // Checked before the increment, so `depth` is only ever raised on a
                           // path that also lowers it again — the two halves cannot drift.
            if self.depth == MAX_NESTING {
                return Err(FilterError::TooDeep);
            }
            self.depth += 1;
            let inner = self.parse_or();
            // Given back before the `?`, not after. An error unwinds this frame
            // exactly as a success does, and a counter returned only on the
            // happy path is one that silently drifts upward the moment anything
            // above here recovers from a failed sub-parse.
            self.depth -= 1;
            let inner = inner?;
            if !self.is_sym(")") {
                // Previously the missing `)` was skipped in silence, which let
                // `(+api or +infra` parse as though the group were closed.
                return Err(FilterError::UnclosedParen);
            }
            self.pos += 1; // consume ')'
            return Ok(inner);
        }
        let Tok { text, quoted } = &self.toks[self.pos];
        let node = leaf(text, *quoted, self.now)?;
        self.pos += 1;
        Ok(node)
    }
}
