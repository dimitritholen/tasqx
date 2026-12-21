//! What the parser says about a word it will not take as sugar.

use tasqx_core::sugar::VALUE_KEYS;
use tasqx_core::ApiError;

/// A single WORD (no internal whitespace) shaped exactly like an attempted
/// `key:value` sugar token that `split_key` already declined — one colon,
/// a lowercase-ASCII-and-underscore key, a non-empty value with no further
/// colon in it — or `None` when it is not that shape. Returns the key.
///
/// By construction anything this returns `Some` for is NOT a real key: a
/// spelling in [`VALUE_KEYS`] with a real value would already have been
/// claimed by `split_key` earlier in the same loop and never reached this
/// arm. The `::`-doubled spelling (D45, `recur::advance_once`) is excluded on
/// purpose by requiring exactly one colon, so a Rust path keeps reading as
/// prose on `modify` exactly as it does on `add`.
///
/// The no-whitespace requirement excludes the whole-element verbatim capture
/// form (`tokenize_argv`'s `is_pure_title` path): a multi-word sentence that
/// happens to contain a colon somewhere (`"note: check this"`) is
/// unambiguously a sentence, not a mistyped key, and only a single suspicious
/// WORD earns the scrutiny — see `ParseContext::Modify`.
pub(super) fn declined_key_shape(word: &str) -> Option<&str> {
    if word.chars().any(char::is_whitespace) {
        return None;
    }
    let (ident, value) = word.split_once(':')?;
    let is_ident = !ident.is_empty() && ident.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    (is_ident && !value.is_empty() && !value.contains(':')).then_some(ident)
}

/// #156: `modify 42 status:done` used to answer `Modified #42 / title <-
/// status:done` at exit 0, silently replacing whatever the task was called.
/// `undo` cannot reach it — a `modify` event records only the values that
/// were SET (D54), never the ones they replaced — so the loss is permanent,
/// not merely silent. The list of known keys is read out of [`VALUE_KEYS`]
/// rather than retyped, so it cannot go stale the way a second copy would.
pub(super) fn unrecognised_modify_field(word: &str, ident: &str) -> ApiError {
    let known: Vec<&str> = VALUE_KEYS.iter().map(|(s, _)| *s).collect();
    ApiError::bad_request(format!(
        "unknown field {ident:?} in `{word}` — modify's inline sugar is {}, plus +tag and !prio; \
         `status` moves through start/stop/done/cancel, not modify. If this was meant as the new \
         title, add another word so it cannot be misread as a key.",
        known.join(", ")
    ))
}

/// #139/D108: `add`'s non-fatal twin of [`unrecognised_modify_field`] — a
/// stderr note, not a refusal, printed once per declined word and never
/// altering `title_words` or the exit code. A plain function (rather than
/// inlining the `format!` at the one `eprintln!` call site) so the message
/// itself is asserted in tests without capturing stderr.
pub(super) fn declined_key_warning(word: &str, ident: &str) -> String {
    format!(
        "warning: {word:?} looks like sugar but {ident:?} isn't a recognized field — kept as \
         title text"
    )
}

/// Names the value and every spelling that would have worked, because `!` has no
/// escape: there is no way to mean a literal bang-word in a title, so the
/// message has to carry the whole way out rather than assume a retype is obvious.
pub(super) fn bad_priority(s: &str) -> ApiError {
    ApiError::bad_request(format!(
        "invalid priority: {s:?} (try !h/!high, !m/!medium, !l/!low — or drop the ! to keep it as title text)"
    ))
}
