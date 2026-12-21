//! Which stored names a shell can insert as one word.

/// Characters a name may contain and still be insertable by a shell as ONE word.
///
/// Conservative on purpose, and short on purpose: every entry has to be harmless
/// unquoted in bash, zsh, fish, elvish AND PowerShell, and the cost of leaving a
/// safe character out is that one more name goes un-offered, while the cost of
/// letting an unsafe one in is a command that runs and does the wrong thing.
/// Project names in this tool are dotted paths (`work.api`) and tags are words,
/// so this covers the real vocabulary with room to spare.
const SAFE_PUNCTUATION: &str = "._-/+:";

/// Can this value be handed to a shell as a completion candidate at all?
///
/// # The problem, which is upstream's and cannot be fixed here
///
/// A candidate is inserted into the command line VERBATIM. `clap_complete` has
/// no shell-quoting layer — bash's registration writes bare values separated by
/// `$_CLAP_IFS` and every other shell's does the equivalent — so a candidate
/// containing a space arrives at the command line as a space, and the shell then
/// splits it into two words. For a project named `my big project`, completing
/// `tasqx add x --project my<TAB>` would produce
/// `tasqx add x --project my big project`, which clap reads as the project `my`
/// and two extra title words.
///
/// That is not a cosmetic failure. On a store that also has a project called
/// `my`, it is a task filed under the wrong project with a corrupted title, at
/// exit 0 — the silent-drop class this codebase hunts, manufactured by the
/// feature that was supposed to stop people typing the wrong thing.
///
/// # Why the obvious fix is not taken
///
/// Emitting the quoted spelling (`"my big project"`, which is what a user must
/// type and what `sugar::parse_add` documents) works in bash, zsh, fish and
/// PowerShell for `sugar_words`, where this module owns the prefix filter. It
/// does NOT work for `projects`, where the engine filters:
/// `retain(|c| c.starts_with(value))` compares the QUOTED candidate against the
/// unquoted word, so the project vanishes from the menu the moment the user
/// types the first letter of its name. One value type with two spellings and two
/// failure modes depending on which surface you press Tab on is worse than one
/// honest limitation.
///
/// # So the limitation is stated instead
///
/// A name a shell would split is not a candidate. The precedent is
/// `task_ids::from_rows`: a row without a usable `short_id` is skipped, because
/// an id the user cannot pass to `done` is not a candidate. A project the user cannot pass to
/// `--project` is not one either. It remains perfectly typable — with the quotes
/// the tool has always required — and `tasqx projects` still lists it; what is
/// lost is the Tab, and what is bought is that no Tab ever produces a command
/// that runs and does something else.
///
/// # What this does NOT answer
///
/// Only whether a SHELL can deliver the name as one word. Whether the composed
/// candidate then survives tasqx's own grammar is a second, independent question
/// — `:x` is perfectly deliverable and `project::x` is still not a project
/// reference — and it is answered by `sugar::parsed_value_of` in `prefixed`.
/// Conflating the two is how a leading-`:` project name shipped as a candidate
/// that filed the task under the default project at exit 0.
pub(super) fn deliverable_as_one_word(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || SAFE_PUNCTUATION.contains(c))
}

/// Can this value stand as a whole argv element — the shape `--project x` and
/// `use x` take?
///
/// [`deliverable_as_one_word`] plus one more refusal: a leading `-`, because
/// such a name is typeable in the middle of a word and unusable at the start of
/// one — clap reads the completed value as a flag.
///
/// Deliberately NOT applied on the sugar surface. There the name is never the
/// whole element; it arrives welded to a prefix, so a tag called `-x` completes
/// to `+-x` and a project called `-x` to `project:-x`, neither of which is
/// flag-shaped and both of which `prefixed`'s round-trip gate then confirms
/// the parser accepts. Applying the flag rule there too withheld those names for
/// a reason that does not hold, which is an under-offer rather than a wrong
/// answer, but it is still a rule stated in a place it is not true.
pub(super) fn standalone_word(value: &str) -> bool {
    deliverable_as_one_word(value) && !value.starts_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule that decides whether a value can be a candidate at all. Read
    /// [`deliverable_as_one_word`] before changing any of these: the `false`
    /// cases are values that would complete into a command that runs and does
    /// something else.
    #[test]
    fn only_values_a_shell_delivers_whole_are_offered() {
        for ok in [
            "work", "work.api", "a_b", "a-b", "C++", "v1/2", "ns:thing", "café",
        ] {
            assert!(
                deliverable_as_one_word(ok),
                "{ok:?} is deliverable unquoted"
            );
        }
        for bad in [
            "",
            "home renovation",
            "a\tb",
            // Unterminated quotes: the shell would not even reach tasqx.
            "say\"hi",
            "it's",
            // The shell eats the backslash, so the value that arrives is not
            // the value that was offered.
            "a\\b",
            // Word-splitting and expansion characters, one per family.
            "a;b",
            "a|b",
            "a$b",
            "a*b",
            "a(b",
        ] {
            assert!(
                !deliverable_as_one_word(bad),
                "{bad:?} must not be a candidate"
            );
        }

        // The leading-dash rule belongs to the WHOLE-WORD surface only. As a
        // standalone `--project` value clap reads it as a flag; welded behind a
        // sugar prefix it is `+-lead`, which is neither flag-shaped nor a
        // problem, and withholding it there was a rule stated where it is not
        // true.
        assert!(deliverable_as_one_word("-lead"));
        assert!(!standalone_word("-lead"));
        assert!(standalone_word("work"));
    }
}
