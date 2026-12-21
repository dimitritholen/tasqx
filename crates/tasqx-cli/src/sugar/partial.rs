//! What a half-typed sugar word is, for shell completion.

use tasqx_core::sugar::{split_key, tag_of, ValueKey, VALUE_KEYS};

/// The key spellings alone, for the docs drift guard: the guide's `add` table
/// restates these, and a restated list nothing compares is how `recur:` shipped
/// as a parser alias no documentation named.
#[cfg(test)]
pub(crate) fn value_key_spellings() -> Vec<&'static str> {
    VALUE_KEYS.iter().map(|(k, _)| *k).collect()
}

/// The sugar VALUE this module would take out of a FINISHED word, or `None` if
/// it would take none and leave the word in the title.
///
/// # Why the completer has to ask
///
/// `complete::candidates` builds a candidate by composing a spelling with a name
/// out of the store — `"project:"` + `":x"` — and a composed word is not
/// automatically a word this parser accepts. That one is `project::x`, which
/// [`split_key`] refuses as a Rust path, so accepting the candidate files the
/// task under the DEFAULT project and leaves the word in the title, at exit 0.
/// Measured, with a store holding a project named `:x`: the completion feature
/// built to prevent exactly that failure was manufacturing it.
///
/// So the completer gates every candidate on this rather than on a character
/// allowlist of its own. The allowlist answers a different question — can a
/// SHELL deliver this as one word — and the two are independent: `:x` is
/// perfectly deliverable and is still not sugar-safe after a `project:`.
///
/// Read out of [`tag_of`] and [`split_key`], the same two functions the parse
/// path dispatches on, so a refusal added to either is honoured by the menu the
/// day it lands. Restating their rules in the completer is the drift shape this
/// repository keeps paying for, and the `::` rule in particular has already
/// moved once.
///
/// The whitespace and quoting cases `tokenize_argv` handles are deliberately
/// not considered here: `candidates::shell_word::deliverable_as_one_word` has
/// already excluded every name containing either, so a word reaching this
/// function is one `tokenize` would hand over intact.
pub(crate) fn parsed_value_of(word: &str) -> Option<&str> {
    tag_of(word).or_else(|| split_key(word).map(|(_, value)| value))
}

/// What a sugar word the user is still TYPING is reaching for, for the shell
/// completion dispatcher (`complete::candidates`).
///
/// The `'static` spelling is carried because the candidate REPLACES the whole
/// word: completing `proj:wo` has to answer `proj:work`, not `project:work`, or
/// Tab rewrites what the user chose to type. Reading the spelling back out of
/// [`VALUE_KEYS`] rather than re-deriving it at the call site is what keeps the
/// two aliases from needing two code paths.
pub(crate) enum Partial<'a> {
    /// `+`, then whatever has been typed of the tag name.
    Tag(&'a str),
    /// A value key, the spelling it was typed with, and the value so far.
    Key(ValueKey, &'static str, &'a str),
    /// `!`, then whatever has been typed of the priority.
    Priority(&'a str),
}

/// Classify a PARTIAL word — the one under the cursor — or `None` when it is
/// ordinary title text.
///
/// # Why this is not [`split_key`] plus [`tag_of`]
///
/// Those two answer "what IS this token", and their refusals are load-bearing on
/// the parse path: a bare `+` names no tag and a valueless `due:` names no date,
/// so both are left in the title (C6). This answers a different question —
/// "what could COME NEXT here" — and for that question a bare `+` and a bare
/// `project:` are the most informative words a user can type. They are the
/// moment the menu is wanted, not the moment it is refused.
///
/// So the empty value is accepted here and nowhere else. Everything else is the
/// same judgement, read out of the same table: the key is resolved ONCE by first
/// prefix match against [`VALUE_KEYS`] (no spelling there prefixes another, so
/// the first match is the only one), and `::` is still a Rust path rather than a
/// key — `project::config<TAB>` must not offer projects any more than
/// `add "see project::config"` may set one.
///
/// A word with no recognised prefix is `None`, and the dispatcher offers
/// nothing for it. Completing bare title words against the sugar vocabulary
/// would put a menu in front of somebody typing prose.
pub(crate) fn classify_partial(word: &str) -> Option<Partial<'_>> {
    if let Some(tag) = word.strip_prefix('+') {
        return Some(Partial::Tag(tag));
    }
    if let Some(prio) = word.strip_prefix('!') {
        return Some(Partial::Priority(prio));
    }
    let (key, spelling, value) = VALUE_KEYS
        .iter()
        .find_map(|&(spelling, key)| Some((key, spelling, word.strip_prefix(spelling)?)))?;
    (!value.starts_with(':')).then_some(Partial::Key(key, spelling, value))
}
