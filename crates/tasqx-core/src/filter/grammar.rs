//! The grammar as text, and the lists of its prefixes, keywords and operators.

/// The filter grammar, in one place, rendered verbatim by `tasqx docs`.
///
/// `VALUE` is a *sequence* of chunks, not one alternative of the two, because
/// quoting is lexical — resolved in `tokenize` before any production below
/// sees the text — so a quoted run may cover a whole token or any part of one:
/// `+"needs paint"`, `project:"Home Renovation"`, `"+api"` and
/// `project:Home" "Renovation` all work and all mean what they look like. See
/// the comment on `filter.rs` for what quoting does and does not change.
///
/// Every value-taking predicate takes a `VALUE`, tags included. There is no
/// form restricted to bare words, which is what the old `WORD` implied.
///
/// A VALUE holding a space MUST be quoted, and the quotes have to REACH this
/// parser — so on a command line they need protecting from the shell as well:
///
/// ```text
/// tasqx list 'project:"Home Renovation"'
/// tasqx list '+"needs paint"'
/// ```
///
/// Nothing puts back quoting the shell removed. `from_argv` explains why at
/// length; the short version is that `project:Home Renovation` is also a valid
/// reading of a whole expression passed as one argument, so guessing meant
/// answering one of the two silently and wrongly. The stray word is refused,
/// and the refusal names the spelling above.
///
/// The example lines live here and not inside the const because
/// `value_prefixes_match_the_grammar` scans it for `key:"` shapes: an example
/// moved inside would count as a seventh predicate, and would then fail that
/// guard's per-line assert outright — the key it derives from
/// `tasqx list 'project:"Home Renovation"'` is `tasqx list 'project:`, which is
/// in no list of prefixes and never will be.
pub const GRAMMAR: &str = "\
filter     := or_expr
or_expr    := and_expr ( \"or\" and_expr )*
and_expr   := term ( \"and\"? term )*        # a space between two terms means \"and\"
term       := \"(\" or_expr \")\" | predicate
predicate  := \"+\" VALUE                    # has this tag; VALUE not empty, lowercased
            | \"-\" VALUE                    # does not have this tag; VALUE not empty, not starting with a dash, lowercased
            | \"@working\"                   # pending or active, and not blocked; a chooser (next, pick, a list with an actor) also skips other holders' live claims
            | \"@blocked\" | \"+blocked\" | \"status:blocked\"   # the blocked flag
            | \"@claimed\"                   # under a live claim, anyone's
            | \"@stalled\"                   # active, with no progress for longer than tasks.stalled_after
            | \"project:\" VALUE
            | \"proj:\" VALUE                  # the same as project:
            | \"status:\" VALUE                # `any` or `all` = every status, done and cancelled too
            | \"priority:\" VALUE
            | \"title:\" VALUE                 # part of the title, in any case
            | WORD | QUOTED                    # a bare word or quoted phrase is \"title:\" of itself
            | \"due.before:\" DATE
            | \"due.after:\"  DATE
            | \"completed.before:\" DATE       # when the task was finished
            | \"completed.after:\"  DATE

VALUE      := CHUNK*                       # chunks abut; nothing may come between them
CHUNK      := WORD | QUOTED
WORD       := a run of characters, none of them whitespace, a quote or a paren
QUOTED     := a run between double quotes; backslash escapes a quote or a backslash
DATE       := any date `due:` accepts      # tomorrow, friday, 2026-07-25,
                                           # \"in 3 days\", eom, 2026-07-20T17:00";

/// Where a value-taking predicate's VALUE comes from.
///
/// The point of the enum, rather than a bare list of prefixes, is that a
/// consumer can ANSWER the question "what values are legal after this prefix?"
/// — which is what the CLI's shell completion needs and what nothing here
/// previously said out loud. `project:` and `+` both take a runtime name, but
/// from two different vocabularies, and `status:` takes a compile-time one; a
/// consumer that could not tell them apart would have to restate the mapping,
/// which is the parallel-list shape `TOKEN_SHAPES`'s own guard exists to
/// prevent one field over.
///
/// **Deliberately NOT `#[non_exhaustive]`.** That attribute would force every
/// out-of-crate `match` to carry a wildcard arm, and the wildcard is precisely
/// what must not exist: a ninth prefix added to [`VALUE_PREFIXES`] has to be a
/// COMPILE ERROR in `tasqx-cli`'s completion dispatcher, not a silently empty
/// menu for the one prefix nobody remembered. The cost is that adding a variant
/// is a breaking change for downstream crates; the workspace has exactly one
/// consumer, and a breaking change that names its own call sites is the cheap
/// half of this trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vocabulary {
    /// A tag name: open, runtime, and drawn from whatever tasks carry.
    Tag,
    /// A project name: open and runtime, exactly as [`Pred::Project`](super::Pred::Project) holding a
    /// `String` rather than an enum records.
    Project,
    /// A [`Status`](crate::types::Status): closed and compile-time, which is why a typo here is
    /// refused by name (see the split in the comment on `filter.rs`) and why it is the one
    /// vocabulary a caller can enumerate without touching a store.
    Status,
    /// A [`Priority`](crate::types::Priority): closed and compile-time on the same terms as `Status`,
    /// so a typo here is refused rather than answered with a silent "no tasks".
    Priority,
    /// A date bound, taking whatever [`crate::datetime::parse_when`] takes.
    /// Open in the strongest sense — the grammar is natural language
    /// (`tomorrow`, `in 3 days`, `eom`) and no module exports a list of accepted
    /// words, because there is no list.
    Date,
    /// Free text matched against the task title (D210): open, runtime, and
    /// offered no candidates, since the title is not a closed list.
    Text,
}

/// Value-taking predicate prefixes, i.e. the ones a quoted VALUE can follow,
/// each with the vocabulary its value is drawn from.
///
/// Kept beside the grammar it mirrors and pinned to it by
/// `value_prefixes_match_the_grammar`, because a seventh `key:` predicate added
/// to `GRAMMAR` alone would silently lose shell quoting on that key only.
/// `+`/`-` are here for the same reason they are in the grammar: a tag is a
/// VALUE like any other, it just spells its key as punctuation.
///
/// **Public, and the visibility is the decision.** It was private and read by
/// the (since deleted) spacing hint alone until `tasqx-cli` grew shell completion, which has to
/// answer "what token shapes may follow here?" on every Tab press. The
/// alternative was a second copy of these eight strings in the CLI — the exact
/// drift `token_shapes_name_every_value_prefix` was written to police after the
/// `completed.` pair was added to the grammar and forgotten in the refusal
/// message. A second copy in another crate would have been worse than the one
/// that guard already caught, because no guard in this crate can see it. So the
/// list is exported instead, and its consumers read it rather than restating it.
///
/// The order is the grammar's, and is what a completion menu shows.
pub const VALUE_PREFIXES: [(&str, Vocabulary); 11] = [
    ("project:", Vocabulary::Project),
    ("proj:", Vocabulary::Project),
    ("status:", Vocabulary::Status),
    ("priority:", Vocabulary::Priority),
    ("due.before:", Vocabulary::Date),
    ("due.after:", Vocabulary::Date),
    ("completed.before:", Vocabulary::Date),
    ("completed.after:", Vocabulary::Date),
    ("+", Vocabulary::Tag),
    ("-", Vocabulary::Tag),
    ("title:", Vocabulary::Text),
];

/// The predicates that are a whole token by themselves — no value, no prefix.
///
/// The other half of the vocabulary [`VALUE_PREFIXES`] exports, and public for
/// the same reason: a consumer offering the grammar to a user needs all of it,
/// and half a menu is the shape this codebase keeps paying for.
///
/// `+blocked` and `status:blocked` are deliberately absent although
/// `predicate` accepts them. They are alternative spellings of `@blocked`, and
/// a menu that offers one concept three ways is noise; `@blocked` is the
/// canonical one, and it is the one the grammar lists first.
///
/// Pinned to [`GRAMMAR`] in both directions by `keywords_match_the_grammar`.
pub const KEYWORDS: [&str; 2] = ["@working", "@blocked"];

/// D236's valueless predicate, kept apart from [`KEYWORDS`] so that public
/// array's type stays the one tasqx-core released. A consumer offering the
/// grammar offers both, in this order.
pub const CLAIM_KEYWORDS: [&str; 1] = ["@claimed"];

/// D359's valueless predicate, apart from [`KEYWORDS`] for the reason
/// [`CLAIM_KEYWORDS`] is. A consumer offering the grammar offers all three.
pub const STALLED_KEYWORDS: [&str; 1] = ["@stalled"];

/// The boolean operators that join terms.
///
/// Not predicates: each one is an error on its own (`expected a filter term`)
/// and means something only between two terms, which is what
/// `operators_join_terms_rather_than_being_ones` pins. Exported beside the
/// predicates because a consumer teaching the grammar has to teach these too —
/// `or` is the only way to express a disjunction, and a completion menu that
/// silently omitted it would leave the boolean half of D8's grammar
/// undiscoverable.
pub const OPERATORS: [&str; 2] = ["and", "or"];

/// The token shapes an error message offers when it refuses one.
///
/// One string, two call sites. It was two hand-typed copies of the same
/// sentence, which is the parallel-list shape D30 rules against: adding
/// `completed.before:`/`completed.after:` meant editing both, and a filter that
/// accepts a token its own error message does not mention teaches the user that
/// the token does not exist. `token_shapes_name_every_value_prefix` pins it to
/// `VALUE_PREFIXES` so a seventh `key:` predicate cannot be advertised by the
/// grammar and omitted from the refusal.
pub(super) const TOKEN_SHAPES: &str =
    "+tag, -tag, @working, @blocked, @claimed, @stalled, project: (or proj:), \
                            status:, priority:, title:, due.before:, due.after:, completed.before: or \
                            completed.after:";
