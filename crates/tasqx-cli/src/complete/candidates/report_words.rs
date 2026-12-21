//! `report`'s tail: a `group_by` axis at the first word, then the filter grammar.

use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};

use super::filter_grammar::filter_candidates;

/// `report`'s tail: `filter_words` plus the `group_by` axis its FIRST word may
/// be.
///
/// `report_params` (`verbs/report.rs`) reads `args[0]` as a `group_by` when it names one
/// and treats the whole tail as a filter otherwise, so at the first word BOTH
/// vocabularies are legal — `tasqx report project` and `tasqx report +api` are
/// each valid and mean different things. At every later word only filter grammar
/// is: `tasqx report project status` reads `status` as a title term (D210), not
/// an axis. Measured against the built binary, both spellings.
///
/// # The residual over-offer, named rather than papered over
///
/// The axes are offered at `arg_index == 0`, and that index does not mean what
/// its name suggests: it is `0` for the first word AND for the second (measured;
/// see [`super::escaped_word_completer_at`] for the table and the upstream
/// lines). So `tasqx report project st<TAB>` — the second word, where a
/// `group_by` is no longer legal — is also offered `status`.
///
/// That is an over-offer and it is the lesser of the two available failures:
///
///  * choosing the candidate produces a refusal on stderr, because `report`
///    rejects an axis word past the first (D210: a bare word is otherwise a
///    title term), naming `title:status` for the other meaning.
///  * withholding the axes entirely to avoid it would leave `tasqx report <TAB>`
///    — the primary spelling, and a closed compile-time vocabulary the tool
///    knows exactly — answering with filter tokens only. That is an under-offer
///    on the common case bought with a wrong menu removed from the rare one.
///
/// There is no third option: a completer is handed the index and the partial
/// word and nothing else, so "is this the first word?" is not a question this
/// seam can ask. If `clap_complete` ever passes a true word index, the `0` arm
/// below becomes exact and
/// `tests/completion/filter_candidates.rs::a_report_group_by_is_offered_where_it_is_legal` is
/// where that shows up.
pub(crate) fn report_words() -> ArgValueCompleter {
    super::escaped_word_completer_at(|arg_index, word| {
        // The axes first: at the first word they are the likelier intent, and
        // clap's engine preserves the order a provider returns within one tag.
        let mut out = match arg_index {
            0 => group_by_candidates(word),
            _ => Vec::new(),
        };
        out.extend(filter_candidates(word));
        out
    })
}

/// The `report` axes, read out of `engine::SUMMARY_GROUP_BY` — the same const
/// `report_params` dispatches on and the MCP schema renders from.
///
/// Needs no [`super::lookup`]: the vocabulary is compiled in, like `!` on the
/// sugar surface.
fn group_by_candidates(typed: &str) -> Vec<CompletionCandidate> {
    tasqx_core::engine::SUMMARY_GROUP_BY
        .iter()
        .filter(|axis| axis.starts_with(typed))
        .map(|axis| CompletionCandidate::new(*axis))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::filter_words;
    use super::super::tests::values;
    use super::*;

    /// `report`'s tail is the filter grammar PLUS the group_by axes, and only at
    /// the first word.
    ///
    /// Both positions are asserted because offering filter tokens where an axis
    /// belongs and offering an axis where only a filter token is legal are two
    /// different wrong menus, and a test of one position cannot see the other.
    /// The axes come from `engine::SUMMARY_GROUP_BY`, the same const
    /// `report_params` dispatches on.
    #[test]
    fn report_offers_its_axes_at_the_first_word_and_not_later() {
        // `report_words` is an `ArgValueCompleter`; drive it the way the engine
        // does rather than calling a private helper, so the wiring is included.
        let completer = report_words();
        let at = |index: usize, word: &str| -> Vec<String> {
            values(completer.complete_at(index, std::ffi::OsStr::new(word)))
        };

        let first = at(0, "");
        for axis in tasqx_core::engine::SUMMARY_GROUP_BY {
            assert!(
                first.iter().any(|c| c == axis),
                "`report <TAB>` must offer the axis {axis:?}, got {first:?}"
            );
        }
        // ...and the filter grammar alongside it, because `report +api` is a
        // valid first word too.
        assert!(first.iter().any(|c| c == "@working"), "got {first:?}");
        // `priority` the axis and `priority:` the predicate are both legal at
        // the first word and both must be offered — the same double answer
        // `project`/`project:` already gets below, on the same grounds: #187
        // added `priority:` to the filter grammar, and `report priority` was
        // already a valid axis, so both readings of `pri<TAB>` are real.
        assert_eq!(at(0, "pri"), ["priority", "priority:"]);
        // `project` the axis and `project:` the predicate are both legal at the
        // first word and both must be offered; they are different tokens.
        // `proj:` (#229 item 5) joins as a third, the alias predicate.
        assert_eq!(at(0, "pro"), ["project", "project:", "proj:"]);

        // Past the first word an axis is no longer legal — `tasqx report project
        // status` reads `status` as a title term (D210) — so the menu is filter
        // grammar only.
        let later = at(1, "");
        for axis in tasqx_core::engine::SUMMARY_GROUP_BY {
            assert!(
                !later.iter().any(|c| c == axis),
                "the axis {axis:?} is offered where only a filter token parses, \
                 got {later:?}"
            );
        }
        assert!(later.iter().any(|c| c == "@working"), "got {later:?}");
        assert_eq!(at(1, "pro"), ["project:", "proj:"]);
    }

    /// The two seams must agree about the grammar: whatever `list` offers for a
    /// word, `report` offers too, plus the axes at the first word and nothing
    /// else.
    ///
    /// It is the guard against the likelier of the two `report` mistakes — not a
    /// wrong axis, but a second copy of the filter dispatcher that drifts. There
    /// is one dispatcher and this says so.
    ///
    /// # Why `+` and `-` are not in the word list
    ///
    /// Those two reach the [`Vocabulary::Tag`] arm, which calls [`tag_names`] and
    /// so [`super::lookup`] — and `lookup` prefers a reachable DAEMON before it
    /// falls back to `$TASQX_DB`. In an in-process unit test that means opening
    /// whatever store the machine running `cargo test` points at. This was not a
    /// worry: it was measured, by copying a store to a directory holding only
    /// `tasks.db` and watching the `-shm`/`-wal` sidecars appear when this test
    /// ran alone.
    ///
    /// Two things were wrong with that, and the second is the one that bites.
    /// The suite must not read the developer's live data — the sibling test
    /// `a_title_word_offers_nothing_and_a_bang_offers_priorities` in
    /// `capture_sugar/tests.rs` says so and excludes the same arms for the same
    /// reason. And the body performs several independent reads and asserts them EQUAL, so on the
    /// maintainer's own machine, where tasqx is the live task manager and a
    /// daemon is the single writer, a task added between two of them reddens a
    /// test with nothing wrong in the code.
    ///
    /// The store-free words below already prove the relation this test is about
    /// — including a value arm, via `status:`, whose vocabulary is compiled in.
    /// The tag arms are proven against a SEEDED store through the real binary in
    /// `tests/completion/filter_candidates.rs::a_filter_position_completes_the_shipped_grammar`,
    /// which is the only place that proof means anything anyway.
    #[test]
    fn report_adds_to_the_filter_menu_rather_than_replacing_it() {
        let filter = filter_words();
        let report = report_words();
        for word in ["", "@", "pro", "status:", "due.", "zzq"] {
            let os = std::ffi::OsStr::new(word);
            let shared = values(filter.complete_at(0, os));
            let extended = values(report.complete_at(0, os));
            assert!(
                extended.ends_with(&shared),
                "`report {word}<TAB>` must offer everything `list {word}<TAB>` \
                 does; got {extended:?} against {shared:?}"
            );
            assert_eq!(
                values(report.complete_at(1, os)),
                shared,
                "past the first word `report` is the filter grammar and nothing \
                 more"
            );
        }
    }
}
