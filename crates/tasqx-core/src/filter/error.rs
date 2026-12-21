//! Why a filter is refused, and the message a caller shows for it.

use super::grammar::TOKEN_SHAPES;
use super::parser::MAX_NESTING;
use super::*;

/// Why a string is not a filter (or, from [`split_words`], not a word list).
///
/// `Display` is the message a caller shows; `From<FilterError> for String`
/// lets `.map_err(ApiError::bad_request)` take it as it took the plain text.
#[derive(Debug)]
pub enum FilterError {
    /// A token left over once the expression ended, such as a stray `)`.
    Unexpected(String),
    /// A `"` with no closing `"`; `context` names the surface refusing it.
    UnterminatedQuote {
        /// The surface the input arrived on: `filter`, `task text`, `title`.
        context: String,
    },
    /// A `\` inside quotes followed by anything but `"` or `\`.
    UnknownEscape {
        /// The surface the input arrived on.
        context: String,
        /// The character after the backslash.
        escaped: char,
    },
    /// Nothing where an operand must be: a dangling `and`/`or`, or `()`.
    ExpectedTerm,
    /// More `(` groups open at once than the parser allows.
    TooDeep,
    /// A `(` that is never closed.
    UnclosedParen,
    /// A `--x` token: a mistyped flag, not a tag exclusion.
    UnknownFlag(String),
    /// `project:` with no value.
    EmptyProject,
    /// `title:` with no value.
    EmptyTitle,
    /// `status:` with a value outside the status set.
    UnknownStatus(String),
    /// `priority:` with a value no priority spelling matches.
    UnknownPriority(String),
    /// A date bound the date grammar cannot read.
    BadDate {
        /// The predicate, such as `due.before`.
        prefix: &'static str,
        /// The date grammar's own refusal.
        message: String,
    },
    /// A date bound that resolved to a string the instant parser rejects.
    UnreadableInstant {
        /// The predicate, such as `due.before`.
        prefix: &'static str,
        /// The bound as typed.
        value: String,
        /// What it resolved to.
        resolved: String,
    },
    /// A token that is no predicate this grammar knows.
    UnknownToken(String),
}

impl std::fmt::Display for FilterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FilterError::Unexpected(t) => write!(f, "unexpected {t:?} in filter"),
            FilterError::UnterminatedQuote { context } => write!(
                f,
                "unterminated '\"' in {context} (a quoted value must be closed; \
                 write \\\" for a literal quote)"
            ),
            FilterError::UnknownEscape { context, escaped } => write!(
                f,
                "unknown escape \"\\{escaped}\" in {context} (inside quotes only \
                 \\\" and \\\\ are escapes)"
            ),
            FilterError::ExpectedTerm => f.write_str("expected a filter term"),
            FilterError::TooDeep => {
                write!(f, "filter nests more than {MAX_NESTING} '(' groups deep")
            }
            FilterError::UnclosedParen => f.write_str("unclosed '(' in filter"),
            FilterError::UnknownFlag(tok) => write!(
                f,
                "unknown flag {tok:?} (a tag exclusion takes one dash, as -tag; \
                 filter tokens are {TOKEN_SHAPES})"
            ),
            FilterError::EmptyProject => f.write_str(
                "`project:` needs a value — e.g. project:finly-next, or \
                 project:\"tasqx review 2026-09\" when it contains a space",
            ),
            FilterError::EmptyTitle => f.write_str(
                "`title:` needs a value — e.g. title:review, or \
                 title:\"weekly planning\" when it contains a space",
            ),
            FilterError::UnknownStatus(v) => write!(
                f,
                "unknown status {v:?} (expected one of: {} — or `status:blocked` \
                 for the derived blocked flag)",
                Status::accepted()
            ),
            FilterError::UnknownPriority(v) => write!(
                f,
                "unknown priority {v:?} (expected one of: {})",
                Priority::SPELLINGS
                    .iter()
                    .map(|(s, _)| *s)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            FilterError::BadDate { prefix, message } => {
                write!(f, "`{prefix}:` needs a date — {message}")
            }
            FilterError::UnreadableInstant {
                prefix,
                value,
                resolved,
            } => write!(
                f,
                "`{prefix}:{value}` resolved to an unreadable instant {resolved:?}"
            ),
            FilterError::UnknownToken(tok) => {
                write!(f, "unknown filter token {tok:?} (expected {TOKEN_SHAPES})")
            }
        }
    }
}

impl From<FilterError> for String {
    fn from(e: FilterError) -> String {
        e.to_string()
    }
}
