use clap::CommandFactory;

use super::*;
use crate::Cli;

/// Drive the REAL engine over the REAL command tree, through [`prepassed`],
/// with a test-only provider on `list`'s filter positional.
///
/// Test-only because Task 7 has not attached the live one yet, and the
/// property under test belongs to the seam rather than to whichever
/// candidates the provider eventually returns. `words` is the command line
/// the shell passes (program name included) and `index` is the cursor word,
/// both exactly as `clap_complete`'s registrations supply them.
///
/// # The fixture must never stand in for a MISSING or BROKEN shipped one
///
/// `Arg::add` REPLACES: extensions are keyed by `TypeId`, so installing this
/// wrapper over a completer `command/list.rs` already attached discards it, and
/// every test below then measures the fixture. That is not hypothetical — it
/// was measured. With a bare `ArgValueCompleter` attached to `List::filter`,
/// the two seam tests below stayed green across three forced rebuilds while
/// the real binary offered nothing at all for `list -ne<TAB>` and
/// `list -needs<TAB>`.
///
/// The assertion that caught that demanded the positional carry NOTHING, and
/// it did its job: it fired the moment `candidates::filter_words` was
/// attached, and sent the author to write the proof that was missing —
/// `tests/completion/filter_candidates.rs::a_filter_position_completes_the_shipped_grammar`,
/// which drives the SHIPPED provider against a seeded store through the real
/// binary. It cannot stay in that form, because the shipped completer is now
/// permanent; deleting it outright would leave the next fixture free to
/// measure itself again, which is the failure it was added for.
///
/// So it is INVERTED rather than removed, and the inverted form is stronger:
/// the shipped completer must be present AND must answer [`RESTORE_PROBE`]
/// before this fixture may replace it. A removed attachment is `None` here,
/// a bare `ArgValueCompleter` is `Some(false)`, and both fail loudly at the
/// masking site rather than being quietly stood in for. What the fixture
/// buys, and what the shipped provider cannot give in-process, is a
/// DETERMINISTIC vocabulary: these tests are about the escape/restore seam
/// and the engine's classification of a dash token, not about which tags a
/// store happens to hold, and reaching a store from a unit test would mean
/// reading whatever `$TASQX_DB` points at on the developer's machine.
fn candidates_for(words: &[&str], index: usize) -> Vec<String> {
    let mut cmd = Cli::command().mut_subcommand("list", |sc| {
        sc.mut_arg("filter", |a| {
            assert_eq!(
                restores_the_escaped_dash(&a),
                Some(true),
                "`list filter` must carry the shipped, dash-restoring \
                 completer before this fixture replaces it for the seam \
                 tests. `None` means the attachment was removed and these \
                 tests would go on passing against a surface that offers \
                 nothing; `Some(false)` means it was replaced with a bare \
                 `ArgValueCompleter`, which is the defect the seam exists to \
                 prevent. Fix `command/list.rs`, not this assertion."
            );
            a.add(escaped_word_completer(|current| {
                ["-needs", "+home", "project:work"]
                    .iter()
                    .filter(|c| c.starts_with(current))
                    .map(|c| CompletionCandidate::new(*c))
                    .collect()
            }))
        })
    });

    // The framing `try_complete_` strips before the engine sees anything:
    // argv[0] is the completer path and everything through the first `--` is
    // the callback's own envelope. Reproduced rather than hand-writing the
    // tail, so the test exercises `prepassed` on the shape it really gets.
    let mut raw: Vec<OsString> = vec![OsString::from("tasqx"), OsString::from("--")];
    raw.extend(words.iter().map(OsString::from));
    let tail = prepassed(raw).0.split_off(2);

    clap_complete::engine::complete(&mut cmd, tail, index, None)
        .expect("the engine must not fail")
        .iter()
        .map(|c| c.get_value().to_string_lossy().into_owned())
        .collect()
}

/// The defect: a partial tag exclusion reached the provider as `\u{1}ne`, so
/// nothing matched and Tab produced an empty list. The live filter provider
/// is attached to this exact positional and would have inherited it.
///
/// Asserted at every length, because the old behaviour was length-dependent
/// and so looked like it worked: the pre-pass only escapes tokens longer than
/// one character, so a bare `-` matched and a two-character `-ne` did not.
/// That is what the fixture vocabulary buys and a store-backed test would
/// not: five lengths of one word, with no seeding and no lookup.
///
/// The SHIPPED provider is proven against a seeded store, through the real
/// binary and the real callback protocol, by
/// `tests/completion/filter_candidates.rs::a_filter_position_completes_the_shipped_grammar`.
/// This one owns the seam; that one owns the surface.
#[test]
fn the_escape_seam_hands_a_provider_the_dash_at_every_length() {
    for typed in ["-", "-n", "-ne", "-need", "-needs"] {
        let got = candidates_for(&["tasqx", "list", typed], 2);
        assert!(
            got.iter().any(|c| c == "-needs"),
            "`list {typed}<TAB>` must reach the filter provider with {typed:?} \
             as the prefix and offer `-needs`, got {got:?}"
        );
    }
}

/// The other half, and the one the obvious fix breaks: restoring the dash for
/// the PROVIDER must not restore it for the ENGINE, which would send the word
/// down `complete_option`'s short-flag branch and grow it into strings that
/// are neither flags nor filter tokens (`-needsh`, `-needsV`).
///
/// The fixture is load-bearing here rather than incidental. This assertion is
/// about the ABSENCE of candidates, so a store-backed version of it passes
/// vacuously whenever the store happens to hold no matching tag — which is
/// most of the time. A provider that always answers `-needs` is what makes
/// "nothing else starting with what was typed" a claim with content.
#[test]
fn the_escape_seam_offers_no_short_flag_junk() {
    for typed in ["-n", "-ne", "-need", "-needs"] {
        for got in candidates_for(&["tasqx", "list", typed], 2) {
            assert!(
                got == "-needs" || !got.starts_with(typed),
                "`list {typed}<TAB>` grew {got:?} out of clap's short flags; \
                 the word reached the engine unescaped"
            );
        }
    }
}

/// The prefixes that never carried a dash must keep working unchanged — the
/// restore is a no-op for them, and a seam that only handled the dash case
/// would be a second code path to get wrong.
#[test]
fn the_other_sugar_prefixes_are_untouched_by_the_restore() {
    assert_eq!(candidates_for(&["tasqx", "list", "+"], 2), ["+home"]);
    assert_eq!(
        candidates_for(&["tasqx", "list", "project:"], 2),
        ["project:work"]
    );
    // A bare word is not completable and must stay that way; offering the
    // whole vocabulary for a title word would be noise, not help.
    assert!(candidates_for(&["tasqx", "list", "zz"], 2).is_empty());
    // And clap's own flags still reach the user in filter position.
    assert!(candidates_for(&["tasqx", "list", ""], 2)
        .iter()
        .any(|c| c == "--json"));
}

/// The guard's own guard: [`restores_the_escaped_dash`] must answer `false`
/// for the shape it exists to catch, not merely `true` for the good one.
///
/// The previous version of [`escaping_drift`] asserted
/// `get::<ArgValueCandidates>().is_none()` and nothing else, which is a
/// condition the tree satisfies whether or not anyone is paying attention —
/// it had never failed, and when the failing case was constructed by hand it
/// still did not fail. A guard nobody has watched fail is a comment with a
/// `#[test]` on it, so the failure is exercised here rather than trusted.
///
/// The `bare` arm is the mutation verbatim: an `ArgValueCompleter` that
/// filters against the word it was handed, which is the correct and obvious
/// way to write one and is wrong only because of the pre-pass.
#[test]
fn the_restore_probe_tells_a_wrapped_completer_from_a_bare_one() {
    let wrapped = clap::Arg::new("filter").add(escaped_word_completer(|_| {
        Vec::<CompletionCandidate>::new()
    }));
    assert_eq!(
        restores_the_escaped_dash(&wrapped),
        Some(true),
        "a completer built by `escaped_word_completer` must answer the probe"
    );

    let bare = clap::Arg::new("filter").add(ArgValueCompleter::new(|current: &OsStr| {
        let current = current.to_string_lossy().into_owned();
        ["-needs", "+home"]
            .iter()
            .filter(|c| c.starts_with(&current))
            .map(|c| CompletionCandidate::new(*c))
            .collect::<Vec<_>>()
    }));
    assert_eq!(
        restores_the_escaped_dash(&bare),
        Some(false),
        "a bare ArgValueCompleter must NOT answer the probe; if it does, the \
         guard cannot tell the two apart and passes on the defect"
    );

    assert_eq!(
        restores_the_escaped_dash(&clap::Arg::new("filter")),
        None,
        "an unattached positional is not a defect and must be distinguishable \
         from a failing one"
    );
}
