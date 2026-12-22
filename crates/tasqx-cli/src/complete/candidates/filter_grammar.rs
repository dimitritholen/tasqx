//! The read-side filter grammar: the tokens a filter tail takes, and the values
//! behind each prefix.

use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use tasqx_core::filter::{self, Vocabulary};
use tasqx_core::{Priority, Status};

use super::project_names::project_names;
use super::tag_names::tag_names;
use super::MAX_VALUE_CANDIDATES;

#[cfg(test)]
mod tests;

/// The filter DSL, for the positional tail of a command in
/// `argv::FILTER_COMMANDS` whose words are filter grammar and nothing else.
///
/// `report` is the one member that is NOT this — its first word may be a
/// `group_by` axis — and it takes `report_words` instead.
///
/// # Where the vocabulary comes from
///
/// `tasqx_core::filter`, variant by variant, and none of it is restated here.
/// The eight value prefixes, the two valueless keywords and the two operators
/// were all private to that module until this provider needed them; the
/// alternative was a second copy of twelve strings in a second crate, which is
/// the drift `filter::tests::grammar_lists::token_shapes_name_every_value_prefix` already
/// caught ONCE inside core — where a guard could see it. Across a crate
/// boundary no guard here could. See `filter::VALUE_PREFIXES` for why the
/// visibility change is the cheaper half of that trade.
///
/// # Why an `ArgValueCompleter`, through `escaped_word_completer`
///
/// A completer because the seam has to READ the partial word: `+`, `-`,
/// `project:` and a bare `@w` are four different questions and only the word
/// says which. Through [`super::escaped_word_completer`] because this is a
/// filter positional and the argv pre-pass escapes the leading dash of every
/// `-tag` before the engine sees it — a bare `ArgValueCompleter` here is handed
/// `\u{1}ne` where the user typed `-ne` and answers nothing for every tag
/// EXCLUSION while `+tag` and `project:x` keep working. Four of five prefixes is
/// the worst version of this defect because it looks finished;
/// `complete::escaping_drift` fails the build for it.
pub(crate) fn filter_words() -> ArgValueCompleter {
    super::escaped_word_completer(filter_candidates)
}

/// The dispatcher: what filter token can follow the partial word `typed`?
///
/// A word carrying a value prefix asks about that prefix's vocabulary; anything
/// else is asking what shapes exist at all.
pub(super) fn filter_candidates(typed: &str) -> Vec<CompletionCandidate> {
    let Some((prefix, vocabulary, value)) = value_prefix_of(typed) else {
        return token_shapes(typed);
    };
    // Matched variant by variant with no wildcard, which is why
    // `filter::Vocabulary` is deliberately not `#[non_exhaustive]`: a ninth
    // prefix added to core has to be a compile error here rather than a menu
    // that is silently empty for exactly the predicate nobody remembered.
    match vocabulary {
        // Both tag prefixes take the same vocabulary and the composed word is
        // what tells them apart — which is the round-trip gate's business, not
        // this arm's. `-` is the one that only works because of the escape
        // seam above.
        Vocabulary::Tag => composed(prefix, value, tag_names()),
        // ARCHIVED PROJECTS INCLUDED, unlike `--project` on a write command, and
        // the difference is what the receiving command does. `add`, `modify` and
        // `use` refuse an archived project outright, so offering one there is a
        // menu entry whose only outcome is an error. A filter is a READ and the
        // engine really does serve it: measured against the built binary, with a
        // project archived through `project.archive`, `tasqx list
        // project:oldstuff` prints its task, `export` exports it and `report`
        // counts it, all at exit 0. Withholding the name would make completion
        // offer LESS than the command accepts, which reads as "that project is
        // gone" — the same under-offer `projects_including_archived` was split
        // out to fix on `chart burndown --project`, which is now also reachable
        // through this same filter positional's own `project:<name>` (#663/D173).
        Vocabulary::Project => composed(prefix, value, project_names(true)),
        // The one closed vocabulary in the grammar, and the only arm that needs
        // no store at all. `Status::ALL` is the same five variants `Status::parse`
        // accepts, so the menu and the refusal cannot disagree.
        //
        // `status:blocked` is deliberately absent although the grammar accepts
        // it: it is a third spelling of `@blocked`, which the keyword menu
        // already offers, and `Status::parse` refuses it anyway — so it falls out
        // of this list rather than being excluded by a rule stated here.
        Vocabulary::Status => composed(
            prefix,
            value,
            Status::ALL.iter().map(|s| s.as_str().to_string()).collect(),
        ),
        // The other closed vocabulary, on the same terms as `Status` above:
        // `Priority::ALL` is the same three variants `Priority::parse` accepts,
        // so the menu and the filter's refusal cannot disagree.
        Vocabulary::Priority => composed(
            prefix,
            value,
            Priority::ALL
                .iter()
                .map(|p| p.as_str().to_string())
                .collect(),
        ),
        // An OPEN natural-language vocabulary, for the reason the sugar
        // dispatcher's date keys record: `due.before:` takes whatever
        // `datetime::parse_when` takes — `tomorrow`, `friday`, `in 3 days`,
        // `eom`, `2026-07-25` — and no module exports a list of accepted words
        // because there is no list. A hand-written menu of three of them would
        // be a fifth copy of a vocabulary that has four already (D30), and it
        // would teach that the other spellings do not work.
        //
        // This arm is belt-and-braces, and that was found by mutation rather
        // than reasoned: replacing it with `composed(prefix, value, [today,
        // tomorrow, friday])` changes NOTHING, because the round-trip gate
        // refuses every one of them — a date bound resolves its value away at
        // parse time, so `Filter::sole_value` answers `None` and no composed
        // date can ever survive. Emitting one takes bypassing `composed`
        // entirely, which is the shape `a_date_bound_offers_nothing_because_its
        // _vocabulary_is_open` was re-pointed at once that was measured.
        Vocabulary::Date => Vec::new(),
        // A title is free text with no list to offer.
        Vocabulary::Text => Vec::new(),
    }
}

/// The value prefix `word` carries, LONGEST first, plus what has been typed of
/// its value.
///
/// Longest-match for the reason `sugar::classify_partial` orders `VALUE_KEYS`
/// that way: the registry holds prefixes that could shadow one another, and
/// resolving by first match makes the answer depend on the order somebody
/// happened to write them in. Nothing in today's eight overlaps; that is a
/// property of today's eight, not of the lookup.
fn value_prefix_of(word: &str) -> Option<(&'static str, Vocabulary, &str)> {
    filter::VALUE_PREFIXES
        .iter()
        .filter_map(|&(prefix, vocabulary)| Some((prefix, vocabulary, word.strip_prefix(prefix)?)))
        .max_by_key(|(prefix, _, _)| prefix.len())
}

/// The token SHAPES the grammar accepts, for a word that has not committed to
/// one yet.
///
/// Three registries, joined and filtered by what has been typed, and no fourth
/// list of its own. A `key:` shape is offered as a stub the user goes on typing
/// — `p<TAB>` gives `project:`, and `project:<TAB>` then gives the names — which
/// is why this menu is NOT run through the round-trip gate that
/// [`composed`] applies: `status:` and `due.before:` do not parse on their own
/// and are not meant to, exactly as `and` and `or` do not. They are prefixes of
/// a token, not tokens, and the question this menu answers is "what may I type
/// here", not "what may I press Enter on".
///
/// **Not run through `deliverable_as_one_word` either**, and that is a
/// decision rather than an omission. That rule asks whether a shell can deliver
/// a value out of the USER'S STORE, where the answer is unknown and a wrong
/// guess files a task somewhere else; these twelve strings are tasqx's own fixed
/// grammar, printed in its help, its manual and its refusal messages.
///
/// # `@` in PowerShell, which is a real hazard and was measured wrongly
///
/// An earlier version of this comment claimed the rule would drop `@working` and
/// `@blocked` "for a hazard that does not exist", on the strength of running
/// `tasqx list @working` in PowerShell and seeing tasks. That probe cannot fail:
/// `@working` is pending|active, so an ordinary store returns the same rows
/// whether the token arrives or is thrown away.
///
/// With a probe that can fail, the hazard is there and it is the silent-drop
/// class:
///
/// ```text
///   PS> tasqx list @nonsensetoken     -> every task, exit 0
///   PS> tasqx list '@nonsensetoken'   -> unknown filter token, exit 2
/// ```
///
/// PowerShell's splatting operator claims a leading `@` even in an argument to a
/// native executable, and the token does not arrive mangled — it disappears, and
/// the command runs without it. Tab-completing `@blocked` there listed EVERY
/// task at exit 0.
///
/// So the two `@` shapes are emitted QUOTED under PowerShell and bare
/// everywhere else. That is possible only because this menu is reached through
/// an `ArgValueCompleter` and owns its own prefix filter: it matches on the bare
/// spelling — which is what the user is typing — and writes the quoted one. An
/// `ArgValueCandidates` is prefix-filtered by the engine against the word, so a
/// quoted candidate would vanish from the menu at the first keystroke, which is
/// the same trap `deliverable_as_one_word`'s doc records for quoted values.
///
/// Withholding them under PowerShell was the alternative and is worse: it is a
/// four-of-five under-offer on tasqx's own grammar, which is the shape this
/// module argues against everywhere else. Re-measure with a token that can fail
/// before changing any of this. The other eleven shapes were re-measured in
/// PowerShell and pass through untouched, so the special case stays as narrow as
/// the defect.
///
/// `(` and `)` are grammar terminals and are deliberately in none of the three
/// registries, so they are not offered. Both reasons point the same way: they
/// are lexical structure rather than predicates, and a bare `(` is the one
/// candidate no shell delivers — bash calls it a syntax error and PowerShell
/// opens a subexpression, which is precisely the class
/// `deliverable_as_one_word` refuses for a stored value.
fn token_shapes(typed: &str) -> Vec<CompletionCandidate> {
    let quote_at_signs = super::shell_is_powershell();
    filter::KEYWORDS
        .into_iter()
        .chain(filter::CLAIM_KEYWORDS)
        .chain(filter::STALLED_KEYWORDS)
        .chain(filter::OPERATORS)
        .chain(filter::VALUE_PREFIXES.iter().map(|&(prefix, _)| prefix))
        // Matched on the BARE spelling, always: it is what the user is typing,
        // and filtering on the quoted one would make `@<TAB>` answer nothing.
        .filter(|shape| shape.starts_with(typed))
        .map(|shape| {
            if quote_at_signs && shape.starts_with('@') {
                CompletionCandidate::new(format!("'{shape}'"))
            } else {
                CompletionCandidate::new(shape)
            }
        })
        .collect()
}

/// Filter `values` by what has been typed, weld the prefix back on, and keep
/// only the words the FILTER PARSER reads back as the value they were built
/// from.
///
/// The twin of `prefixed` on the read side, and it is a separate function
/// rather than a parameter of that one because the two answer to different
/// parsers: `prefixed` asks `sugar::parsed_value_of` (the write path), this asks
/// `filter::Filter` (the read path), and a single function taking "which parser"
/// would be one call site deciding a question that belongs to the grammar.
///
/// # The round-trip gate, and the case that makes it a VALUE check
///
/// Asking only whether the composed word PARSES is not enough, and the counter-
/// example is not hypothetical: a tag genuinely named `blocked` composes
/// `+blocked`, which parses perfectly — as the derived blocked flag
/// (`filter/predicate.rs` claims that spelling before the tag branch), not as the
/// tag. Offering it means Tab silently swaps "tasks tagged blocked" for "tasks
/// with an unresolved dependency", at exit 0, which is the silent-drop class
/// manufactured by the feature built to prevent it. `Filter::sole_value` answers
/// `None` there and the candidate is withheld.
///
/// The gate also covers the refusals a character rule would have had to restate:
/// a tag named `-lead` composes `--lead`, which the grammar refuses as a
/// mistyped flag (and *must* — that refusal is what lets `argv` tell a filter
/// token from a flag one token at a time), and an empty value composes a bare
/// `+`, which is an unknown token. Neither is spelled out here, because reading
/// the answer out of the parser is what keeps this from drifting when the
/// parser's refusals move — and they have moved once already.
///
/// # Where the cap goes
///
/// AFTER the prefix filter, exactly as `prefixed` does and for the reason
/// [`MAX_VALUE_CANDIDATES`] records: capping the sorted vocabulary first makes a
/// tag that exists and uniquely matches what was typed silently absent from its
/// own menu, which is a wrong answer rather than a shorter one. Measured at 252
/// tags on the sugar surface, where `+api<TAB>` answered nothing.
fn composed(prefix: &str, typed: &str, values: Vec<String>) -> Vec<CompletionCandidate> {
    values
        .into_iter()
        .filter(|value| value.starts_with(typed))
        .filter_map(|value| {
            let word = format!("{prefix}{value}");
            // TWO parsers, because two of them stand between the candidate and
            // the filter. `crate::argv` decides whether the word reaches the
            // filter tail at all on the CLI; `filter::Filter` decides what the
            // tail then means. Asking only the second offered `-h` for a tag
            // named `h` — valid filter grammar, and clap's help flag before it
            // ever gets there, so choosing it printed help at exit 0.
            (crate::argv::reaches_the_filter_tail(&word) && parses_back_to(&word, &value))
                .then_some(word)
        })
        .take(MAX_VALUE_CANDIDATES)
        .map(CompletionCandidate::new)
        .collect()
}

/// Does the filter parser take `value` back out of `word`?
///
/// `Timestamp::now()` for the reason `argv::filter_flag_error` gives for the
/// same call: `Filter::parse` needs an instant to resolve a relative date bound
/// against, and no composed candidate is ever a date — the [`Vocabulary::Date`]
/// arm returns nothing — so which instant it is cannot matter.
fn parses_back_to(word: &str, value: &str) -> bool {
    filter::Filter::parse(word, crate::clock::now()).is_ok_and(|f| f.sole_value() == Some(value))
}
