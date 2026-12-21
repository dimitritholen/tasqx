//! The word under the cursor, escaped for the engine and restored for the
//! provider: the pre-pass a completion's argv gets, and the completers that
//! undo it.

use std::ffi::{OsStr, OsString};

use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};

#[cfg(test)]
mod tests;

/// Run the completion words through [`crate::argv::prepass`], leaving the
/// callback's own framing alone.
///
/// The words a shell hands a completer are RAW ARGV, and tasqx cannot parse raw
/// argv: `-needs` is valid filter grammar and looks exactly like a flag, which
/// is why [`crate::run`] does not call `Cli::parse()` at all. `clap_complete`'s
/// engine parses the words it is given against the same `clap::Command`, so it
/// inherits the same problem and needs the same fix. Without this,
/// `tasqx list -needs<TAB>` misbehaves in a place no other guard looks, because
/// every existing test exercises the parse path and not the completion path.
///
/// The pre-pass is applied to the tail AFTER `--` and to nothing else, which is
/// forced by how `try_complete_` reads its input: it drops `args[0]`, drains
/// through the first `--`, and treats an empty remainder as "emit the
/// registration". Pre-passing the whole vector would rewrite the sentinel's own
/// neighbourhood, and pre-passing an invocation that has no `--` would disturb
/// the registration branch — which is selected precisely by that emptiness.
///
/// The tail is a complete argv in its own right: the shell passes the command
/// line starting at the program name (bash's `words=("${COMP_WORDS[@]}")`), and
/// [`crate::argv::prepass`] expects exactly that shape, scanning from index 1.
///
/// # The word being completed is escaped too, and that is deliberate
///
/// The obvious reading of this function is that escaping the *partial* word is
/// an accident — the pre-pass exists to keep clap's PARSE honest, and the engine
/// never parses the current word (`complete()` returns the moment its cursor
/// reaches the target, so words at and after it are never classified). Leaving
/// it raw was tried and MEASURED, against the real engine with a provider
/// attached to `list`'s filter positional:
///
/// ```text
///   current word escaped (this code)   raw (the "obvious fix")
///   -ne      -> []                     -> [-needs, -neh, -neV]
///   -needs   -> []                     -> [-needs, -needsh, -needsV]
/// ```
///
/// Both columns are wrong, in opposite directions. Raw reaches the provider but
/// drags in junk: `complete_arg` calls `complete_option` for the current word
/// whenever no `--` has been seen, `complete_option` sends anything matching
/// `-x…` down its short-flag branch, and `parse_shortflags` does not check that
/// the letters name real flags — it just prefixes every short the command
/// declares, so `-needs` grows `-needsh` and `-needsV`. Neither is a flag and
/// neither is a tag exclusion; they are unusable strings.
///
/// The escape is what makes that branch unreachable, and it is not a trick: it
/// states tasqx's grammar to the engine. A single-dash token longer than one
/// character IS a tag exclusion and can never be a flag (`argv.rs`), so flags
/// are not candidates for it, and the sentinel is how the engine is told.
///
/// So the escape stays and the missing half is the RESTORE. The command path
/// already has one — `run()` calls [`crate::argv::unescape`] on the parsed
/// filter tail before any value is used — and the Tab path needs the same thing
/// at its own boundary: [`escaped_word_completer`], which restores the dash
/// before a candidate provider ever sees the word. Escape and restore are
/// symmetric on both paths or they are broken on one; this is the second half of
/// that pair, and its absence is what made a provider on a filter positional
/// return nothing.
///
/// A `note` line takes [`crate::argv::note_completion`] instead; the `bool`
/// says the cursor sits on a note's subverb slot.
pub(super) fn prepassed(raw: Vec<OsString>) -> (Vec<OsString>, bool) {
    let Some(sep) = raw.iter().position(|a| a == "--") else {
        return (raw, false);
    };
    let mut out: Vec<OsString> = raw[..=sep].to_vec();
    let mut tail = raw[sep + 1..].to_vec();
    // bash names the word under the cursor; the other shells complete the last.
    let cursor = std::env::var("_CLAP_COMPLETE_INDEX")
        .ok()
        .and_then(|i| i.parse().ok())
        .unwrap_or(tail.len().saturating_sub(1));
    let on_subverb = crate::argv::note_completion(&mut tail, cursor);
    match on_subverb {
        Some(_) => out.extend(tail),
        None => out.extend(crate::argv::prepass(tail).argv),
    }
    (out, on_subverb.unwrap_or(false))
}

/// Wrap a candidate provider for a positional whose words [`prepassed`] escapes,
/// restoring the leading dash before the provider sees the partial word.
///
/// **Every completer on a filter or capture-sugar positional must be built with
/// this**, and the drift guard below fails the build for one that is not. The
/// reason is [`prepassed`]'s: by the time the engine asks "what can follow
/// `-ne`?", the word is `\u{1}ne`, and a provider handed that matches nothing.
/// It is the completion-path twin of [`crate::argv::unescape`].
///
/// Deliberately an `ArgValueCompleter` rather than an `ArgValueCandidates`, and
/// the two are not interchangeable here. `ArgValueCandidates` yields a fixed list
/// that the ENGINE then prefix-filters (`complete_custom_arg_value`:
/// `retain(|c| c.starts_with(value))`) against the word as the engine holds it —
/// still escaped, and nothing this seam does can reach that filter, because it
/// runs after the provider has returned. `ArgValueCompleter` is handed the word
/// and filters itself, which is the only shape where restoring the dash first
/// can have any effect at all.
///
/// That difference is invisible at the call site and fails in exactly the
/// direction this codebase keeps getting hurt by: `+home` and `project:x` would
/// work (no escape applies, nothing starts with a dash) while every tag
/// EXCLUSION quietly returned nothing. A completer that serves four of five
/// prefixes is worse than one that serves none, because it looks finished.
///
/// The claim in the second paragraph — that a completer not built with this
/// fails the build — is enforced by TWO guards, one per half, and naming only
/// the first was wrong: [`escaping_drift`] skips every subcommand outside
/// `argv::FILTER_COMMANDS`, so it does not see `add` or `modify` at all, and a
/// bare `ArgValueCompleter` on the capture-sugar positionals passed it. The
/// sugar half is held by `candidates::tests::every_sugar_positional_offers_sugar`.
/// Both recognise one of these by ANSWERING [`RESTORE_PROBE`] rather than by any
/// label it wears; see that constant for why the recognition has to be
/// behavioural.
// Live on both halves now: `command/task.rs` builds `add`'s title and `modify`'s
// rest with this, and every positional in `argv::FILTER_COMMANDS` with this or
// with [`escaped_word_completer_at`]. `escaping_drift` no longer tolerates an
// unattached one.
pub(crate) fn escaped_word_completer<F>(candidates: F) -> ArgValueCompleter
where
    F: Fn(&str) -> Vec<CompletionCandidate> + Send + Sync + 'static,
{
    escaped_word_completer_at(move |_, word| candidates(word))
}

/// [`escaped_word_completer`] for a provider whose answer depends on WHERE in a
/// multi-value positional the word sits.
///
/// One caller: `report`, whose tail is not pure filter grammar — its first word
/// may be a `group_by` axis (`verbs::report_params`), and offering `project` or
/// `status` where only a filter token is legal is a menu entry whose only
/// outcome is `unknown filter token`, exit 2.
///
/// # What `arg_index` actually is, MEASURED rather than read
///
/// `clap_complete`'s doc calls it "the position of the value being completed
/// within an argument's `num_args` range, starting at 0", which reads as a
/// word index. On an unbounded `Vec<String>` positional it is NOT one, and the
/// difference is exactly one word. Driven through `engine::complete` against
/// this crate's real command tree:
///
/// ```text
///   tasqx report <TAB>                 -> 0
///   tasqx report project <TAB>         -> 0     <-- the second word, also 0
///   tasqx report project +a <TAB>      -> 1
///   tasqx report project +a +b <TAB>   -> 2
/// ```
///
/// The first word takes `complete_arg`'s `ParseState::ValueDone` arm, which
/// passes a hardcoded `0` (`engine/complete.rs`); every later word takes
/// `ParseState::Pos((_, num_arg))` and passes `num_arg - 1`, and `num_arg` is 1
/// for the second word. So `0` means "the first OR the second word" and there is
/// no discriminator that separates them — a completer is handed the index and
/// the partial word, and nothing else.
///
/// The consequence is stated where it is decided (`candidates::report_words`)
/// rather than worked around here: this seam reports what upstream reports.
pub(crate) fn escaped_word_completer_at<F>(candidates: F) -> ArgValueCompleter
where
    F: Fn(usize, &str) -> Vec<CompletionCandidate> + Send + Sync + 'static,
{
    ArgValueCompleter::new(Restoring(candidates))
}

/// The one place the escaped dash is restored on the Tab path, and the one place
/// [`RESTORE_PROBE`] is answered.
///
/// A named type rather than a closure because [`ValueCompleter`]'s blanket impl
/// for `Fn(&OsStr) -> …` cannot see `arg_index`: it implements `complete` only
/// and inherits the default `complete_at`, which throws the index away. Writing
/// both halves by hand is what makes `report`'s position-dependent menu
/// expressible at all — and both halves are written, deliberately, because
/// [`restores_the_escaped_dash`] probes each: a hand-written impl that restored
/// in one and not the other is the asymmetry this seam would hide.
struct Restoring<F>(F);

impl<F> clap_complete::engine::ValueCompleter for Restoring<F>
where
    F: Fn(usize, &str) -> Vec<CompletionCandidate> + Send + Sync,
{
    /// The engine never calls this — `complete_arg_value` goes straight to
    /// [`ValueCompleter::complete_at`] — so it exists for callers outside the
    /// engine, and it answers as position 0 because that is the position a
    /// caller with no index in hand is asking about.
    fn complete(&self, current: &OsStr) -> Vec<CompletionCandidate> {
        self.complete_at(0, current)
    }

    fn complete_at(&self, arg_index: usize, current: &OsStr) -> Vec<CompletionCandidate> {
        let word = crate::argv::unescaped(&current.to_string_lossy());
        // Answered before the provider is consulted, so the probe never reaches
        // one and never costs a store lookup. See `RESTORE_PROBE`.
        if word == RESTORE_PROBE {
            return vec![CompletionCandidate::new(RESTORE_PROBE_ANSWER)];
        }
        (self.0)(arg_index, &word)
    }
}

/// The word [`escaping_drift`] hands every attached completer, in its RESTORED
/// spelling: the guard sends `argv::escaped(RESTORE_PROBE)` and a completer
/// built by [`escaped_word_completer`] sees this.
///
/// # Why the guard cannot just look for a marker
///
/// The obvious guard is structural — tag the arg when the wrapper is attached,
/// then assert the tag is there. It was rejected because the tag and the
/// completer are two separate `ArgExt`s (`clap::Arg`'s extensions are keyed by
/// `TypeId`, and the engine looks up `ArgValueCompleter` and nothing else), so
/// they can only ever be attached as two independent acts. A guard on the tag
/// then checks that somebody remembered to write the tag, which is a different
/// proposition from "the dash is restored" and fails in the same silent
/// direction the whole seam exists to prevent.
///
/// # Why it cannot compare candidate sets either
///
/// The other obvious guard is `complete(escaped) == complete(raw)`, which needs
/// no cooperation from the code under test. It is vacuous here: every provider
/// this seam will carry answers `-tag` out of the user's live store, the guard
/// runs in-process with no store, and both sides come back empty. A bare
/// completer would pass it.
///
/// # So the completer answers
///
/// What is left is a word the wrapper recognises AFTER restoring, whose answer
/// is therefore proof the restore ran inside the shipped closure. It costs one
/// string comparison per Tab press, on a path that is about to spend up to
/// 150 ms reading a database, and it is the only shape measured to fail for a
/// bare `ArgValueCompleter` — the mistake Task 7 is most likely to make, which
/// compiles, reads correctly, and leaves `list -ne<TAB>` empty.
///
/// U+007F for the same reason [`crate::argv`] picked U+0001 for its sentinel: a
/// control character no shell produces by accident, so no real completion can
/// collide with it. A user who somehow types it gets one nonsense candidate
/// instead of a wrong one.
const RESTORE_PROBE: &str = "-\u{7f}restore-probe";

/// What a completer built by [`escaped_word_completer`] answers [`RESTORE_PROBE`]
/// with. Distinct from the probe so a completer that merely echoes its input
/// cannot pass by accident.
const RESTORE_PROBE_ANSWER: &str = "\u{7f}restored";

/// Did the completer attached to `pos` restore the escaped dash before its
/// provider saw the word? `None` when nothing is attached.
///
/// Separate from the guard that calls it so the guard's own failure mode is
/// testable: `the_restore_probe_tells_a_wrapped_completer_from_a_bare_one`
/// drives this both ways, because a guard that has only ever returned `true` is
/// a guard nobody has checked can return `false`.
#[cfg(test)]
pub(super) fn restores_the_escaped_dash(pos: &clap::Arg) -> Option<bool> {
    let completer = pos.get::<ArgValueCompleter>()?;
    let probe = OsString::from(crate::argv::escaped(RESTORE_PROBE));
    let answered =
        |got: Vec<CompletionCandidate>| got.iter().any(|c| c.get_value() == RESTORE_PROBE_ANSWER);
    // `complete_at` is the entry point the engine actually uses
    // (`engine/complete.rs:360`), so it is the one that must hold. `complete` is
    // probed too: `ValueCompleter`'s default `complete_at` delegates to it, but a
    // hand-written impl can override one and not the other, and this seam is
    // exactly where that asymmetry would go unnoticed.
    Some(answered(completer.complete_at(0, &probe)) && answered(completer.complete(&probe)))
}
