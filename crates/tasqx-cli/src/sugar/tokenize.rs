//! Argv words to sugar tokens: what a quoted argument keeps together and what a
//! space splits.

use tasqx_core::sugar::{is_sugar_token, phone_words, split_key, tag_of, VALUE_KEYS};
use tasqx_core::ApiError;

/// Turn argv into sugar tokens, respecting boundaries the shell already drew.
///
/// An element like `repeat:every 3 days` only exists because the user wrote
/// `repeat:"every 3 days"` and the shell stripped the quotes — re-splitting it
/// would discard their intent. An element that still carries its own quotes
/// (`repeat:"every 3 days"` passed through literally) goes to [`tokenize`],
/// which understands them.
pub(super) fn tokenize_argv(args: &[String]) -> Result<Vec<SugarTok>, ApiError> {
    let mut out = Vec::new();
    for arg in args {
        // `split_key`, not a bare `starts_with` over VALUE_KEYS: an element the
        // parse loop will hand to the title must not first be honored whole as a
        // "value". Otherwise `add "fix recur::advance_once and bound it"` became
        // ONE title word carrying the whole element, since the value it was
        // honored as was then declined downstream.
        let shell_quoted_value = !arg.contains('"')
            && arg.chars().any(char::is_whitespace)
            && (split_key(arg).is_some() || is_spaced_tag(arg));
        if shell_quoted_value {
            // The shell drew this boundary, so the value is quoted in every
            // sense that matters here — nothing about it was guessed.
            out.push(SugarTok {
                text: arg.clone(),
                quoted: true,
            });
        } else if arg.contains('"') && !could_contain_sugar(arg) {
            // #140: a literal `"` is grammar to the ONE shared scanner (D30)
            // — it opens a quoted span there and nothing tells it "this one
            // is just a quote the user typed". That is right for a sugar
            // VALUE (`project:"Home Renovation"`) and wrong for prose that
            // never meant to delimit anything: `add 'He said "hello" to me'`
            // silently dropped both quotes at exit 0, and the escape the
            // resulting "unterminated quote" error recommends does not even
            // work outside an already-open span — `\"` mid-prose opens a NEW
            // quote (the backslash is an ordinary character until then),
            // which then runs off the end of input and refuses the whole
            // command. An element with no `+`, `!` or `VALUE_KEYS` spelling
            // anywhere cannot contain sugar no matter how its quotes scan, so
            // it is never handed to the scanner: whatever quotes or
            // backslashes were typed reach the title exactly as typed.
            out.push(SugarTok {
                text: arg.clone(),
                quoted: false,
            });
        } else {
            let toks = tokenize(arg)?;
            // D36's STORAGE half — "accepted values are stored as given; the
            // trim decides validity, not storage" — which held on the JSON door
            // and not here. An element carrying no sugar IS the title text the
            // user typed, so it is handed over whole instead of as words that
            // the title branch later rejoins with a single space. Rejoining did
            // not merely trim the ends: it rewrote the MIDDLE of the title
            // (`a    b` became `a b`, a literal tab became a space), so
            // `tasqx add "  x  "` and `task.add {"title":"  x  "}` wrote
            // different bytes for one intent — the CLI-vs-API divergence this
            // project keeps paying for.
            //
            // Deliberately narrow. The moment ANY token in the element is sugar
            // the classic one-big-quoted-string capture form is in play
            // (`add "Ship it due:friday +api"`), and there the words are all
            // that can honestly be reconstructed — the sugar tokens are being
            // removed from the middle, so the original spacing no longer
            // describes the title that remains.
            //
            // An element that tokenizes to NOTHING (whitespace only) must keep
            // falling through: dropping it is what makes `tasqx add "   "`
            // reach `req_str` empty and be refused, which D36 requires.
            //
            // The element ITSELF is tested, not only its words, because it is
            // the element that gets pushed. `+ foo` tokenizes to two innocent
            // words (`+` names no tag, `foo` is a word) yet is sugar whole — the
            // loop would read the pushed element as the tag `" foo"`, which is
            // the very mint-a-space-tag outcome `is_spaced_tag` exists to stop.
            let is_pure_title = !arg.contains('"')
                && !toks.is_empty()
                && !is_sugar_token(arg)
                && !toks.iter().any(|t| is_sugar_token(&t.text));
            if is_pure_title {
                out.push(SugarTok {
                    text: arg.clone(),
                    quoted: false,
                });
            } else {
                out.extend(toks);
            }
        }
    }
    Ok(join_phone_numbers(&out))
}

/// Make one token of a phone number that is written with spaces, because `+31`
/// by itself is a tag.
fn join_phone_numbers(toks: &[SugarTok]) -> Vec<SugarTok> {
    let mut out = Vec::with_capacity(toks.len());
    let mut rest = toks;
    while let Some(first) = rest.first() {
        let n = phone_words(rest.iter().map(|t| t.text.as_str())).max(1);
        let texts: Vec<&str> = rest[..n].iter().map(|t| t.text.as_str()).collect();
        out.push(SugarTok {
            text: texts.join(" "),
            quoted: first.quoted,
        });
        rest = &rest[n..];
    }
    out
}

/// One sugar token, plus whether any part of it arrived quoted.
///
/// The flag exists for exactly one consumer: an unquoted `project:` value ends
/// at a space the user may well have typed, so a name that fails to resolve may
/// be a FRAGMENT rather than a typo, and the error has to say which it cannot
/// tell. See `ParsedAdd::project_may_be_truncated`.
pub(super) struct SugarTok {
    pub(super) text: String,
    pub(super) quoted: bool,
}

/// Could ANY word inside `arg` possibly be sugar? A cheap, purely syntactic
/// pre-check used only to decide whether `arg`'s own `"` characters need the
/// quote-aware scanner at all (#140): sugar always opens with `+`, `!`, or one
/// of [`VALUE_KEYS`]'s spellings, so an element containing none of those
/// cannot yield a sugar token no matter how its quotes are read, and its
/// quotes are therefore just prose. Deliberately a substring test, not a
/// per-word one — cheaper, and a false positive here only means the existing
/// (unchanged) scanner path runs, never that a quote is mishandled.
fn could_contain_sugar(arg: &str) -> bool {
    arg.contains('+')
        || arg.contains('!')
        || VALUE_KEYS
            .iter()
            .any(|(spelling, _)| arg.contains(spelling))
}

/// `+tag` is a value key without the colon, so it obeys the same whole-element
/// rule as one.
///
/// `add "painting job" +"needs paint"` reaches us as the element `+needs paint`;
/// re-splitting it stored the tag `needs` and, because the leftover word fell
/// through to the title branch, silently renamed the task to `painting job
/// paint`. On `modify` the same split rewrote the title to `job` outright.
///
/// Stricter than [`tag_of`] on exactly one point: the `+` must be followed by
/// actual content, not by the space itself. `+ foo` does name no tag either way,
/// but honouring it WHOLE here would mint the tag `" foo"` instead.
fn is_spaced_tag(arg: &str) -> bool {
    tag_of(arg).is_some_and(|t| !t.starts_with(char::is_whitespace))
}

/// Whitespace-split, but keep double-quoted spans together and strip the quotes,
/// so `due:"in 3 days"` becomes the single token `due:in 3 days`.
///
/// C8: this is [`tasqx_core::filter::split_words`] and nothing else — the ONE
/// quoting rule, owned by the read side's grammar, which documents it and is
/// tested against it. It used to be a second tokenizer written here, and the two
/// disagreed about the same syntax: `"` was a pure delimiter with no escapes, so
/// `add '+say"hi'` stored the tag `sayhi` and `project:"My \"Big\" Project"`
/// stored `My \Big\ Project`. A value containing a quote could not be written at
/// all, which made the escape the read side documents unmatchable for tags.
///
/// Fallible for the reason the read side is: an unterminated quote is refused,
/// not closed at end of input. Guessing where the user meant it to end is
/// exactly how `sayhi` got stored under a zero exit code.
fn tokenize(raw: &str) -> Result<Vec<SugarTok>, ApiError> {
    let words = tasqx_core::filter::split_words(raw, "task text").map_err(ApiError::bad_request)?;
    let toks: Vec<SugarTok> = words
        .into_iter()
        .map(|w| SugarTok {
            text: w.text,
            quoted: w.quoted,
        })
        .collect();
    Ok(join_phone_numbers(&toks))
}
