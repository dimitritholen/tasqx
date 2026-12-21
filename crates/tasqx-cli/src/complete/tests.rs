use clap::CommandFactory;
use clap_complete::engine::ArgValueCandidates;

use super::restores_the_escaped_dash;
use crate::Cli;

/// Drift guard, read out of clap's own arg table rather than a list kept
/// here: no positional that [`crate::argv::prepass`] can escape into may
/// carry a provider that never sees the dash.
///
/// Two shapes fail, and only the first used to be checked.
///
/// **`ArgValueCandidates`** yields a fixed list the ENGINE prefix-filters
/// (`complete_custom_arg_value`: `retain(|c| c.starts_with(value))`) against
/// the word as the engine holds it — still escaped. Nothing the provider does
/// can reach that filter, so every `-tag` comes back empty.
///
/// **A bare `ArgValueCompleter`** is the likelier mistake, because it is the
/// right TYPE: it is handed the word and filters itself, and it is what Task
/// 7 will reach for. Without [`escaped_word_completer`] around it, the word
/// it filters against is `\u{1}ne` and it matches nothing. This is not a
/// worry, it is a measurement — attaching one to `List::filter` left the four
/// tests in `escaped_word/tests.rs` green across three forced rebuilds while the real
/// binary answered `list -ne<TAB>` and `list -needs<TAB>` with nothing, and
/// answered `list +<TAB>` correctly. Four of five prefixes working is the
/// worst version of this defect: it looks finished.
///
/// The second shape is caught by [`restores_the_escaped_dash`], which asks
/// the completer to prove the restore rather than to carry a label saying so.
/// The commands come from the same set `argv` derives its escaping from, so a
/// filter command added tomorrow is covered the day it is declared.
#[test]
fn escaping_drift() {
    let mut cmd = Cli::command();
    cmd.build();
    let mut checked = 0;
    for sc in cmd.get_subcommands() {
        if !crate::argv::FILTER_COMMANDS.contains(&sc.get_name()) {
            continue;
        }
        for pos in sc.get_positionals() {
            checked += 1;
            assert!(
                pos.get::<ArgValueCandidates>().is_none(),
                "`{} {}` is a positional the pre-pass escapes into, so an \
                 ArgValueCandidates on it is prefix-filtered against the \
                 sentinel and returns nothing for every `-tag`. Build it with \
                 `complete::escaped_word_completer` instead.",
                sc.get_name(),
                pos.get_id()
            );
            match restores_the_escaped_dash(pos) {
                Some(true) => {}
                Some(false) => panic!(
                    "`{} {}` carries an ArgValueCompleter that did not restore \
                     the escaped dash — it will be handed `\\u{{1}}ne` where the \
                     user typed `-ne` and match nothing, silently, for every tag \
                     exclusion while `+tag` and `project:x` keep working. Build \
                     it with `complete::escaped_word_completer`.",
                    sc.get_name(),
                    pos.get_id()
                ),
                // `None` used to be tolerated here and is not any more. It
                // meant "the positional offers clap's own flags and nothing
                // else", which was the state before the filter grammar was
                // completable at all; now it means a filter command whose
                // tail is silent, and the set this loop walks is
                // `FILTER_COMMANDS` — so a filter command added tomorrow
                // fails the build until its tail is completed too, which is
                // the only way "all four" stays true without a second list
                // of four kept somewhere.
                None => panic!(
                    "`{} {}` is the filter tail of a FILTER_COMMANDS \
                     subcommand and offers no candidates, so `tasqx {} +<TAB>` \
                     is silent where the tool knows the whole grammar. Attach \
                     `add = crate::complete::candidates::filter_words()`.",
                    sc.get_name(),
                    pos.get_id(),
                    sc.get_name()
                ),
            }
        }
    }
    assert!(
        checked >= crate::argv::FILTER_COMMANDS.len(),
        "every filter command declares a positional; the guard matched {checked} \
         and would otherwise be vacuous"
    );
}
