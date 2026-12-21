//! The filter's tests, one file per subject, and the helpers they share.

use super::*;

mod dates;
mod grammar_lists;
mod grouping;
mod matching;
mod mutation_scope;
mod quoting;
mod refusals;
mod tree_reads;

/// A fixed reference instant for tests that do not care about dates, so
/// nothing in this module resolves a bound against the wall clock.
fn anchor() -> Timestamp {
    "2026-07-19T12:00:00Z".parse().expect("anchor")
}

/// Parse a filter that the test asserts is valid.
///
/// Every filter below is a hand-written literal, so a parse failure here
/// means the test itself is wrong — worth panicking on rather than
/// threading a Result through assertions about matching.
fn parsed(s: &str) -> Filter {
    Filter::parse(s, anchor()).unwrap_or_else(|e| panic!("test filter {s:?} must parse: {e}"))
}

/// The refusal message for a filter the test asserts is invalid.
///
/// The `Ok` arm panics rather than returning an `Option`, for the same
/// reason `parsed` does: a filter written here to be refused that suddenly
/// parses is a change in the grammar, and the test that named it should say
/// so by name instead of quietly asserting nothing.
fn refused(s: &str) -> String {
    match Filter::parse(s, anchor()) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("test filter {s:?} must be refused, but it parsed"),
    }
}

/// Evaluate `f` against a row that differs from `ctx_for` only in its title.
fn titled(f: &Filter, title: &str) -> bool {
    f.matches(&MatchCtx {
        title,
        ..ctx_for(Status::Pending)
    })
}

fn ctx_for(status: Status) -> MatchCtx<'static> {
    MatchCtx {
        title: "",
        status,
        priority: None,
        project: None,
        tags: &[],
        due: None,
        completed: None,
        blocked: false,
    }
}

fn ctx_tagged(tags: &[String]) -> MatchCtx<'_> {
    MatchCtx {
        title: "",
        status: Status::Pending,
        priority: None,
        project: None,
        tags,
        due: None,
        completed: None,
        blocked: false,
    }
}
