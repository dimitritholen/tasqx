//! A parsed filter: how it is made, matched, and what it can say about itself.

use std::collections::HashMap;
use std::sync::Arc;

use super::matching::{eval, Row};
use super::parser::Parser;
use super::tree::Expr;
use super::words::tokenize;
use super::*;

/// A parsed filter. `Filter::parse` rejects what it cannot parse; `matches`
/// evaluates what it accepted.
#[derive(Debug, Clone)]
pub struct Filter {
    root: Expr,
    shelved: Vec<String>,
    /// The stalled tasks by id, each with when its last progress was (D359).
    /// `None` until a reader looked them up.
    stalled: Option<Arc<HashMap<String, String>>>,
}

impl Filter {
    /// Parse a filter string, or say why it is not a filter.
    ///
    /// An empty string matches everything — that is the caller passing no
    /// filter at all, not a malformed one. Every other input must parse: a
    /// token this grammar does not recognise is an error rather than a term
    /// that quietly matches every row (see the comment on `filter.rs`). So is a
    /// `due.before:`/`due.after:` bound the date grammar cannot read.
    ///
    /// `now` is the instant every relative bound in `input` resolves against.
    /// It is a parameter for the two reasons the comment on `filter.rs` gives: the
    /// bound must resolve once per query rather than once per row, and this
    /// codebase keeps no hidden clock in logic that has to be testable.
    pub fn parse(input: &str, now: Timestamp) -> Result<Filter, FilterError> {
        let toks = tokenize(input)?;
        if toks.is_empty() {
            return Ok(Filter {
                root: Expr::Pred(Pred::Always),
                shelved: Vec::new(),
                stalled: None,
            });
        }
        let mut p = Parser {
            toks,
            pos: 0,
            now,
            depth: 0,
        };
        let root = p.parse_or()?;
        // `parse_or` stops at the first token it cannot continue on. Anything
        // left is unbalanced — a stray `)` — and dropping it would silently
        // evaluate a filter the user did not write.
        if let Some(t) = p.peek() {
            return Err(FilterError::Unexpected(t.to_string()));
        }
        Ok(Filter {
            root,
            shelved: Vec::new(),
            stalled: None,
        })
    }

    /// D215, narrowed by D263: `@working` no longer matches an open task in
    /// one of `projects` (the archived projects the filter does not name).
    /// Only that leaf: `@working or +x` still matches a `+x` task there.
    pub(crate) fn shelve(&mut self, projects: Vec<String>) {
        self.shelved = projects;
    }

    /// Hand the filter the stalled tasks of the store it is about to read
    /// (D359): `@stalled` matches these and no other.
    pub(crate) fn set_stalled(&mut self, tasks: Arc<HashMap<String, String>>) {
        self.stalled = Some(tasks);
    }

    /// Whether the stalled tasks were looked up.
    pub(crate) fn knows_stalled(&self) -> bool {
        self.stalled.is_some()
    }

    /// When task `id` last made progress, `None` when it is not stalled.
    pub(crate) fn stalled_since(&self, id: &str) -> Option<&str> {
        self.stalled.as_ref()?.get(id).map(String::as_str)
    }

    /// True when `ctx` satisfies the filter, title terms (a bare word, a quoted
    /// phrase, `title:`; D210) included: they match against [`MatchCtx::title`].
    ///
    /// `@claimed` and `@stalled` are false here: this has no claim and no event
    /// log to read. A caller that needs them evaluated uses
    /// `Filter::matches_row` (D236, D359).
    pub fn matches(&self, ctx: &MatchCtx) -> bool {
        let row = Row {
            ctx,
            claims: ClaimCtx::default(),
            stalled: false,
        };
        eval(&self.root, &row, &self.shelved)
    }

    /// [`Filter::matches`] for the stored task `id`, with its claim (D236):
    /// `@claimed` reads `claims.claimed_by`, and `@stalled` the tasks
    /// [`Filter::set_stalled`] was given (D359). Leaving other holders' claims out of a caller's
    /// choice is the reader's rule (`task.list` with an `actor`), not the
    /// grammar's, so it holds whatever the filter says.
    pub(crate) fn matches_row(&self, id: &str, ctx: &MatchCtx, claims: ClaimCtx) -> bool {
        let stalled = self.stalled_since(id).is_some();
        let row = Row {
            ctx,
            claims,
            stalled,
        };
        eval(&self.root, &row, &self.shelved)
    }

    /// True when this filter already constrains status, so `report.summary`'s
    /// exclude-cancelled default must step aside rather than silently narrowing
    /// what the caller asked for (DESIGN §12-D24, rule 2). Without it,
    /// `tasqx report status:cancelled` would return an empty table — which reads
    /// as a bug no matter how well documented the default is.
    ///
    /// The walk is structural, over the parsed tree, including `Or` branches: a
    /// lexical `input.contains("status")` would both over-match (`+status-page`)
    /// and under-match (`@working`, which carries no such substring).
    pub fn constrains_status(&self) -> bool {
        constrains_status(&self.root)
    }

    /// Whether `@working` appears anywhere in this filter, `Or` branches
    /// included (D215: the working set leaves out an archived project's tasks
    /// unless the filter names the project).
    pub(crate) fn mentions_working(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(v) | Expr::Or(v) => v.iter().any(walk),
                Expr::Pred(Pred::Working) => true,
                Expr::Pred(_) | Expr::Claimed | Expr::Stalled => false,
            }
        }
        walk(&self.root)
    }

    /// Whether `@stalled` appears anywhere in this filter (D359), so a read
    /// without it never looks at the event log for it.
    pub(crate) fn mentions_stalled(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(v) | Expr::Or(v) => v.iter().any(walk),
                Expr::Stalled => true,
                Expr::Pred(_) | Expr::Claimed => false,
            }
        }
        walk(&self.root)
    }

    /// Whether a `+tag` or `-tag` appears anywhere in this filter, `Or`
    /// branches included: the only leaves that read [`MatchCtx::tags`], so a
    /// filter without one is answered the same with the tags unread (#13).
    pub(crate) fn mentions_tags(&self) -> bool {
        fn walk(e: &Expr) -> bool {
            match e {
                Expr::And(v) | Expr::Or(v) => v.iter().any(walk),
                Expr::Pred(Pred::TagInclude(_) | Pred::TagExclude(_)) => true,
                Expr::Pred(_) | Expr::Claimed | Expr::Stalled => false,
            }
        }
        walk(&self.root)
    }

    /// Whether a row with status `s` can match this filter, from the tree alone
    /// (#13). A `false` is a proof the row cannot match whatever its other
    /// fields say, so a reader may leave every such row unread. A `true` only
    /// means it might.
    ///
    /// Leaves narrow it: `status:`, `@working`, `@blocked` (an open task that is
    /// not a proposal, D145 and D238), `@claimed` (an open task, D236) and
    /// `@stalled` (an active one, D359).
    /// `and` intersects, `or` unites, and every other leaf allows any status.
    pub(crate) fn can_match_status(&self, s: Status) -> bool {
        fn walk(e: &Expr, s: Status) -> bool {
            match e {
                Expr::And(v) => v.iter().all(|c| walk(c, s)),
                Expr::Or(v) => v.iter().any(|c| walk(c, s)),
                Expr::Pred(Pred::Status(want)) => *want == s,
                Expr::Pred(Pred::Working) => matches!(s, Status::Pending | Status::Active),
                Expr::Pred(Pred::Blocked) => s.is_open() && s != Status::Triage,
                Expr::Claimed => s.is_open(),
                Expr::Stalled => s == Status::Active,
                Expr::Pred(_) => true,
            }
        }
        walk(&self.root, s)
    }

    /// Every `project:`/`proj:` value this filter names, duplicates included,
    /// in the order they appear in the tree.
    ///
    /// D109's seam: the vocabulary is open at PARSE time (a project name is
    /// runtime data, not [`Status`]'s closed set — see the split in the
    /// comment on `filter.rs`), but the caller of `parse` — `task.list`,
    /// `report.summary`, `store.export`, the only three call sites (D109) —
    /// holds a live
    /// project table a parsed [`Filter`] does not, and is the seam where an
    /// unknown or wrong-case name can finally be told apart from a legitimate
    /// zero-row answer. This is what a caller walks to ask that question,
    /// rather than restating the tree shape at every call site.
    pub fn project_names(&self) -> Vec<&str> {
        let mut out = Vec::new();
        collect_project_names(&self.root, &mut out);
        out
    }

    /// True when the caller asked for no filtering at all — the empty string,
    /// parsed to `Pred::Always` (see [`Filter::parse`]).
    ///
    /// D171's seam: `store.export` must keep scoping `docs`/`projects`/`events`
    /// OFF for this one case, because D12/D37 promise a byte-identical,
    /// nothing-trimmed round trip for an unfiltered export — including a
    /// project or doc that no task references. Any other filter, even one that
    /// happens to match every row, narrows on purpose and is scoped.
    pub(crate) fn is_unfiltered(&self) -> bool {
        matches!(self.root, Expr::Pred(Pred::Always))
    }

    /// The VALUE carried by the single predicate this filter is — `None` when it
    /// is not exactly one predicate, or when that predicate carries no value.
    ///
    /// # What it is for, and why a bare "does it parse?" is not enough
    ///
    /// This is the read-side twin of `cli/sugar/partial.rs`'s `parsed_value_of`, and it
    /// exists for one caller: the shell completion in `tasqx-cli`, which
    /// composes a candidate out of a prefix from [`VALUE_PREFIXES`] and a value
    /// out of the user's store and must not offer one this parser reads
    /// DIFFERENTLY. Asking only whether the composed word parses is not the same
    /// question, and the difference is not theoretical:
    ///
    ///  * a tag genuinely named `blocked` composes `+blocked`, which parses
    ///    perfectly — as [`Pred::Blocked`], the derived flag, not as that tag.
    ///    Offering it means Tab silently swaps "tasks tagged blocked" for "tasks
    ///    with an unresolved dependency", at exit 0. `sole_value` answers `None`
    ///    there, because `Blocked` carries no value, and the candidate is
    ///    withheld.
    ///  * a tag named `-lead` composes `--lead` under the exclusion prefix,
    ///    which `predicate` refuses as a mistyped flag. That one a
    ///    parse check would also catch; the first one it would not.
    ///
    /// So the gate is "the parser takes the same value back out", and it reads
    /// the answer from the parser rather than from a rule restated in the CLI.
    ///
    /// A date bound answers `None` even though it took a value: the bound is
    /// resolved to a [`Timestamp`] at parse time (see [`Pred::DueBefore`]) and
    /// the string is gone by design. Nothing needs it — the date vocabulary is
    /// open, so no caller composes a date candidate to check.
    pub fn sole_value(&self) -> Option<&str> {
        let Expr::Pred(pred) = &self.root else {
            return None;
        };
        match pred {
            Pred::Project(v) | Pred::TagInclude(v) | Pred::TagExclude(v) => Some(v.as_str()),
            Pred::Status(s) => Some(s.as_str()),
            Pred::Priority(p) => Some(p.as_str()),
            // Matched variant by variant with no wildcard: a predicate added
            // tomorrow must be classified as carrying a value or not, rather
            // than inheriting `None` and quietly dropping its own candidates.
            Pred::DueBefore(_)
            | Pred::DueAfter(_)
            | Pred::AnyStatus
            | Pred::Title(_)
            | Pred::CompletedBefore(_)
            | Pred::CompletedAfter(_)
            | Pred::Working
            | Pred::Blocked
            | Pred::Always => None,
        }
    }
}

fn constrains_status(e: &Expr) -> bool {
    match e {
        Expr::And(v) | Expr::Or(v) => v.iter().any(constrains_status),
        // `@working` counts: it expands to `status in {pending,active}`, so the
        // caller has named a status set just as explicitly as `status:pending`.
        Expr::Pred(Pred::AnyStatus | Pred::Status(_) | Pred::Working) => true,
        Expr::Pred(_) | Expr::Claimed | Expr::Stalled => false,
    }
}

/// [`Filter::project_names`]'s walk, over borrowed [`Pred::Project`] strings so
/// the caller pays no allocation for a filter that names none.
fn collect_project_names<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
    match e {
        Expr::And(v) | Expr::Or(v) => v.iter().for_each(|c| collect_project_names(c, out)),
        Expr::Pred(Pred::Project(name)) => out.push(name.as_str()),
        Expr::Pred(_) | Expr::Claimed | Expr::Stalled => {}
    }
}
