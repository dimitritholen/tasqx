//! The inline capture sugar of `add` and `modify`: `+tag`, `project:`, `!high`.

use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use tasqx_core::Priority;

use crate::sugar::{Partial, ValueKey};

use super::project_names::project_names;
use super::tag_names::tag_names;
use super::MAX_VALUE_CANDIDATES;

#[cfg(test)]
mod tests;

/// The inline capture sugar, for every positional whose words reach
/// `sugar::parse_add`.
///
/// # Why an `ArgValueCompleter`, and why through `escaped_word_completer`
///
/// An [`ArgValueCompleter`] because this seam has to READ the partial word: `+`,
/// `project:`, `!` and `due:` are four different questions and only the word
/// says which one is being asked. An `ArgValueCandidates` is handed nothing
/// and returns a fixed list, so it could only ever answer all four at once —
/// `tasqx add Ship the <TAB>` offering every tag, every project and every
/// priority at a position where the user is typing a title.
///
/// Through [`super::escaped_word_completer`] rather than
/// `ArgValueCompleter::new`, even though the words `add` and `modify` take are
/// never escaped: `argv::prepass` only escapes inside a `FILTER_COMMANDS`
/// subcommand, and neither of these is one. Three reasons, in increasing order
/// of how much they would cost to learn later:
///
///  * `argv::unescaped` is a no-op on a word with no sentinel in it, so the
///    wrapper costs one `strip_prefix` on a path that is about to spend up to
///    150 ms on a database.
///  * It is the house shape. `complete::escaped_word_completer`'s doc says every
///    completer on a filter or capture-sugar positional is built with it, and a
///    reader who finds one that is not has to work out whether that is a
///    decision or an oversight.
///  * `FILTER_COMMANDS` is a set that has already grown once. The day `add`
///    learns a filter tail — or `report`, which is in that set, learns capture
///    sugar — a bare completer here would start returning nothing for every
///    `-tag` while `+tag` and `project:x` kept working, which is the four-of-five
///    failure `escaping_drift` exists to catch and the one this codebase has
///    already paid for once on this branch.
///
/// # One lookup per Tab press
///
/// The branch is decided from the word BEFORE any store is touched, and each arm
/// performs at most one [`super::lookup`]. The 150 ms budget is for the whole
/// lookup, so a dispatcher that fetched projects and tags and then chose between
/// them would be spending two round trips to use one.
pub(crate) fn sugar_words() -> ArgValueCompleter {
    super::escaped_word_completer(sugar_candidates)
}

/// The dispatcher: what can follow the partial word `current`?
///
/// The classification is `sugar::classify_partial`, which reads the same
/// `VALUE_KEYS` table the parser dispatches on, so `proj:` and `project:` are
/// one arm rather than two spellings someone has to remember, and a key added to
/// that table lands here as a non-exhaustive `match` — a compile error — rather
/// than as a prefix that silently offers nothing.
fn sugar_candidates(current: &str) -> Vec<CompletionCandidate> {
    match crate::sugar::classify_partial(current) {
        // Ordinary title text. Offering the sugar vocabulary here would put a
        // menu in front of somebody typing prose, and the user has not asked a
        // question a menu answers.
        None => Vec::new(),
        Some(Partial::Tag(typed)) => prefixed("+", typed, tag_names()),
        Some(Partial::Priority(typed)) => priority_candidates(typed),
        // Matched variant by variant with no wildcard, so the compiler asks
        // whoever adds a key to `VALUE_KEYS` what its Tab press should do.
        Some(Partial::Key(key, spelling, typed)) => match key {
            // The narrow set, for the same reason `--project` takes it: this
            // sugar reaches `add` and `modify`, both of which refuse an
            // archived project.
            ValueKey::Project => prefixed(spelling, typed, project_names(false)),
            // Every remaining key takes an OPEN vocabulary and offers nothing.
            // Dates, recurrence rules, reminder offsets and estimates are
            // natural-language expressions parsed by `tasqx_core::datetime` and
            // `recur`, which hold no list of accepted words — the grammar is
            // `in 3 days`, `every 3 days`, `-30m`, `1h30m`. There is no registry
            // to read, and a hand-written menu of `today`/`tomorrow`/`friday`
            // would be a fourth copy of a vocabulary that has three already
            // (D30). Offering nothing is the honest answer to a question whose
            // answer is "anything a human can write".
            ValueKey::Due
            | ValueKey::Scheduled
            | ValueKey::Wait
            | ValueKey::Repeat
            | ValueKey::Every
            | ValueKey::Remind
            | ValueKey::Estimate => Vec::new(),
        },
    }
}

/// Filter `values` by what has been typed and re-attach the sugar prefix.
///
/// The prefix must come back because the candidate REPLACES the whole word:
/// `+ap<TAB>` has to answer `+api`, not `api`, or Tab deletes the very character
/// that made it a tag. `spelling` is the alias the user typed (`proj:` stays
/// `proj:`), read out of `VALUE_KEYS` by the classifier rather than re-derived
/// here.
///
/// Filtered case-SENSITIVELY, matching what clap's engine does to a possible
/// value (`complete_arg_value`: `name.starts_with(value)`). A completer that
/// filtered more loosely than the rest of the surface would make `+Api<TAB>`
/// behave differently from `--priority Hi<TAB>` for no reason a user could see.
/// # The round-trip gate, and why it is not a character rule
///
/// A composed word is not automatically a word `sugar::parse_add` accepts. The
/// case that shipped: a project may legally be named `:x`, `:x` is perfectly
/// deliverable by a shell, and `project:` + `:x` is `project::x` — which
/// `sugar::split_key` refuses as a Rust path. Accepting that candidate filed the
/// task under the DEFAULT project and appended the word to the TITLE, at exit 0.
/// Measured against the built binary, on a store holding such a project.
///
/// So every candidate is handed back to `sugar::parsed_value_of` and kept only
/// if the parser takes the same value out of it that went in. Reading the answer
/// out of the parser rather than adding `!name.starts_with(':')` here is the
/// point: the `::` refusal already moved once, and a rule restated in two places
/// is the drift shape this repository keeps paying for. It also covers every
/// future key and refusal without this function being touched.
///
/// # Where the cap goes, and why it is here rather than in the readers
///
/// After the prefix filter, so it bounds the MENU rather than the vocabulary.
/// The readers (`tags_from`, `project_names_from`) deliberately do not cap:
/// capping a sorted vocabulary before the user's prefix is consulted makes a tag
/// that exists and uniquely matches what was typed silently absent from its own
/// menu, which is a wrong answer rather than a shorter one.
fn prefixed(spelling: &str, typed: &str, values: Vec<String>) -> Vec<CompletionCandidate> {
    values
        .into_iter()
        .filter(|value| value.starts_with(typed))
        .filter_map(|value| {
            let word = format!("{spelling}{value}");
            (crate::sugar::parsed_value_of(&word) == Some(value.as_str())).then_some(word)
        })
        .take(MAX_VALUE_CANDIDATES)
        .map(CompletionCandidate::new)
        .collect()
}

/// `!high` and friends, read out of [`Priority::SPELLINGS`] — the engine's table,
/// which `--priority`'s `value_parser` and `sugar`'s `!` branch already share.
///
/// The long forms are HIDDEN, by the same rule and for the same reason
/// `priority_parser` hides them on `--priority`: a three-valued concept showing
/// seven candidates is noise, and the canonical spelling is the one to teach.
/// `hide` is asked of the same comparison there — the spelling differing from
/// `Priority::as_str` — rather than a second list of which four are long.
///
/// Hiding does not delete them, which had to be MEASURED because clap's engine
/// drops every hidden candidate whenever a visible one survives
/// (`complete::complete_arg`) and an earlier version of this comment argued from
/// that rule that a hidden `!high` would be unreachable at every prefix. It is
/// not: for a non-empty word that does not start with `-`, `complete_option`
/// contributes nothing, so there are no surrounding visible flags to trigger the
/// drop. Measured against the built binary — `!` answers `!H !M !L`, `!hi`
/// answers `!high`, `!me` answers `!medium !med` — which is exactly the shape
/// `--priority` has, and is why the two surfaces now agree instead of diverging
/// with a justification that was false.
///
/// Needs no [`super::lookup`]: the vocabulary is compiled in, so `!<TAB>` is the
/// one sugar prefix that answers without reading the store at all.
fn priority_candidates(typed: &str) -> Vec<CompletionCandidate> {
    Priority::SPELLINGS
        .iter()
        .filter(|(spelling, _)| spelling.starts_with(typed))
        .map(|(spelling, p)| {
            CompletionCandidate::new(format!("!{spelling}")).hide(*spelling != p.as_str())
        })
        .collect()
}
