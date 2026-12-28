//! One token to one leaf of the tree.

use super::tree::Expr;
use super::words::{tokenize, Tok};
use super::*;
use crate::datetime::DueBound;

/// Map a single token to a leaf predicate, or say why it is not one.
///
/// The error names the token and the shapes that would have worked. A filter
/// is typed by hand far more often than it is generated, so the message is the
/// whole user experience of a typo.
fn predicate(tok: &str, now: Timestamp) -> Result<Pred, FilterError> {
    if tok == "@working" {
        return Ok(Pred::Working);
    }
    if tok == "@blocked" || tok == "+blocked" || tok == "status:blocked" {
        return Ok(Pred::Blocked);
    }
    if let Some(rest) = tok.strip_prefix('+') {
        if !rest.is_empty() {
            return Ok(Pred::TagInclude(rest.to_lowercase()));
        }
    }
    if let Some(rest) = tok.strip_prefix('-') {
        // A tag name may not itself begin with `-`, so `--anything` is not an
        // exclusion — it is a mistyped flag. This rule is load-bearing, not
        // tidiness. It is what lets the CLI tell a filter token apart from a
        // flag one token at a time (`cli/argv.rs` hides the single dash of
        // `-tag` from clap and leaves every `--x` for clap to judge), and it is
        // the only check at all on the API and MCP paths, where a filter string
        // arrives with no clap in front of it. Parsed as an exclusion,
        // `--jsn` meant "exclude the tag `-jsn`", excluded nothing, and
        // returned EVERY task with exit 0 — a typo silently widening the result
        // set, the exact failure this module refuses unknown tokens to prevent.
        //
        // The message says "flag", not "token", because that is what a user who
        // hits this actually typed. Note it offers no quoted escape hatch: the
        // tokenizer resolves quotes before this point, so `-"-x"` arrives here
        // as `--x` and a tag whose name begins with `-` is genuinely not
        // excludable. Claiming otherwise would be worse than saying nothing.
        if rest.starts_with('-') {
            return Err(FilterError::UnknownFlag(tok.to_string()));
        }
        if !rest.is_empty() {
            return Ok(Pred::TagExclude(rest.to_lowercase()));
        }
    }
    // `proj:` is the write side's alias for `project:` (`tasqx-cli`'s
    // `sugar.rs`, and the manual documents it); the read side used to refuse
    // it, which meant an alias learned from `add` or the manual hit a wall
    // on every read verb sharing this one parser (#229 item 5).
    if let Some(v) = tok
        .strip_prefix("project:")
        .or_else(|| tok.strip_prefix("proj:"))
    {
        // The empty value is refused, for the reason the `status:` arm below
        // states and every other value prefix already obeys: `project:` names no
        // project, and a token that names nothing is unknown rather than a
        // constraint that matches nothing.
        //
        // It was the ONE prefix that accepted it, and the exception was silent
        // in the way this codebase hunts: `tasqx list project:` printed
        // "No tasks." at exit 0, `tasqx list +api project:` narrowed a real
        // filter to nothing just as quietly, and `tasqx export project:` wrote a
        // well-formed backup envelope containing none of the store's tasks — a
        // backup that looks fine and holds nothing. Every sibling exits 2.
        //
        // Found because shell completion began offering `project:` as a stub the
        // user goes on typing, which put the one silent token in the grammar a
        // single keystroke away from Enter.
        if v.is_empty() {
            // The token IS recognised — `project:` is one of `TOKEN_SHAPES` —
            // so "unknown filter token" contradicts the message's own list.
            // The fault is the missing value, and saying so is the only
            // repair an agent can retry into something that actually parses.
            return Err(FilterError::EmptyProject);
        }
        return Ok(Pred::Project(v.to_string()));
    }
    if let Some(v) = tok.strip_prefix("status:") {
        // Note this is reached only AFTER `status:blocked` was claimed above:
        // `blocked` is a derived flag, not a member of the status set, so it
        // must not be offered here as a status and must not be refused either.
        //
        // The empty value falls in here too and is refused with everything else.
        // `status:` names no status, and the grammar already treats an empty
        // value that way one predicate over: a bare `+` or `-` is an unknown
        // token, not a tag that matches nothing.
        return Status::parse(v)
            .map(Pred::Status)
            .ok_or_else(|| FilterError::UnknownStatus(v.to_string()));
    }
    if let Some(v) = tok.strip_prefix("priority:") {
        // Delegates to `Priority::parse` rather than restating its table, for
        // the reason its own docs give: the write side (`task.add`, `!high`) and
        // this predicate must accept exactly the same spellings, or a caller
        // could set a priority through one door that the other cannot find.
        // The empty value falls through to `None` and is refused with the rest,
        // the same rule `status:` and `project:` already apply.
        return Priority::parse(v)
            .map(Pred::Priority)
            .ok_or_else(|| FilterError::UnknownPriority(v.to_string()));
    }
    if let Some(v) = tok.strip_prefix("due.before:") {
        return Ok(Pred::DueBefore(bound(v, "due.before", now)?));
    }
    if let Some(v) = tok.strip_prefix("due.after:") {
        return Ok(Pred::DueAfter(bound(v, "due.after", now)?));
    }
    // The completion pair, tested AFTER `due.` so neither prefix can shadow the
    // other. The same date grammar and the same D33 refusal of an unreadable
    // value; a day is where it begins or ends here, for a completion is a stamp.
    if let Some(v) = tok.strip_prefix("completed.before:") {
        return Ok(Pred::CompletedBefore(moment(v, "completed.before", now)?));
    }
    if let Some(v) = tok.strip_prefix("completed.after:") {
        return Ok(Pred::CompletedAfter(moment(v, "completed.after", now)?));
    }
    Err(FilterError::UnknownToken(tok.to_string()))
}

/// Map one token to a tree leaf: the D210 terms first, then [`predicate`].
///
/// A token `predicate` does not know is free text for the title when it is a
/// bare word or a quoted phrase. A word that merely LOOKS like a token stays
/// refused: a `key:value` with an unknown key (`remind:any`) is a mistyped
/// predicate, and a leading `+`/`-`/`@` is a mistyped tag, flag or keyword. A
/// quoted phrase is taken at its word, colon and all. Every other refusal
/// (`status:nope`, `due.before:`) passes through untouched.
pub(super) fn leaf(tok: &str, quoted: bool, now: Timestamp) -> Result<Expr, FilterError> {
    if !quoted && tok == "@claimed" {
        return Ok(Expr::Claimed);
    }
    if !quoted && tok == "@stalled" {
        return Ok(Expr::Stalled);
    }
    if let Some(v) = tok.strip_prefix("title:") {
        if v.is_empty() {
            return Err(FilterError::EmptyTitle);
        }
        return Ok(Expr::Pred(Pred::Title(v.to_lowercase())));
    }
    if let Some(v) = tok.strip_prefix("status:") {
        if v.eq_ignore_ascii_case("any") || v.eq_ignore_ascii_case("all") {
            return Ok(Expr::Pred(Pred::AnyStatus));
        }
    }
    match predicate(tok, now) {
        Ok(p) => Ok(Expr::Pred(p)),
        Err(e @ FilterError::UnknownToken(_)) => {
            let looks_like_token =
                tok.starts_with(['+', '-', '@']) || (!quoted && tok.contains(':'));
            if tok.is_empty() || looks_like_token {
                Err(e)
            } else {
                Ok(Expr::Pred(Pred::Title(tok.to_lowercase())))
            }
        }
        Err(e) => Err(e),
    }
}

/// The words of `input` that search the titles without a `title:` before them,
/// as the parser reads them. In a list they are handy; a command that changes
/// what it finds refuses them, as `2` there is a title and not task 2.
pub fn bare_words(input: &str, now: Timestamp) -> Result<Vec<String>, FilterError> {
    let joins = |t: &Tok| {
        let mut signs = ["(", ")", "and", "or"].iter();
        !t.quoted && signs.any(|sign| t.text.eq_ignore_ascii_case(sign))
    };
    let is_title = |t: &Tok| matches!(leaf(&t.text, t.quoted, now), Ok(Expr::Pred(Pred::Title(_))));
    let mut words = tokenize(input)?;
    words.retain(|t| !joins(t) && !t.text.starts_with("title:") && is_title(t));
    Ok(words.into_iter().map(|t| t.text).collect())
}

/// [`bound`] for a stamp: a day is taken from the local calendar (D377).
fn moment(value: &str, prefix: &'static str, now: Timestamp) -> Result<Timestamp, FilterError> {
    let side = match prefix {
        "completed.after" => datetime::Side::After,
        _ => datetime::Side::Before,
    };
    datetime::parse_moment(value, now, side).map_err(|e| FilterError::BadDate {
        prefix,
        message: e.message,
    })
}

/// Resolve a date bound against `now`, or say why it is not a date.
///
/// It delegates to the parser of [`datetime::parse_when`] rather than restating what a date
/// may look like, which is the whole point: the bound accepts exactly what
/// `due:` accepts because it is the same parser, so the two cannot drift and
/// the tool cannot advertise a spelling its own filter rejects. That includes
/// the zone: a clock time in a bound is on the clock here, as it is in `due:` (D382).
///
/// The refusal is D27's rule applied to a value: a bound nobody can read is a
/// caller error, and a read path loses nothing by refusing it — the user
/// retypes. Matching nothing instead is a wrong answer shaped exactly like a
/// right one. `parse_when`'s message already names the offending value and
/// lists the accepted forms, so it is passed through rather than reworded.
fn bound(value: &str, prefix: &'static str, now: Timestamp) -> Result<DueBound, FilterError> {
    let side = match prefix {
        "due.after" => datetime::Side::After,
        _ => datetime::Side::Before,
    };
    datetime::parse_due_bound(value, now, side).map_err(|e| FilterError::BadDate {
        prefix,
        message: e.message,
    })
}
