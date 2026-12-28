//! What the parser says about a word it will not take as sugar.

use tasqx_core::sugar::{ValueKey, VALUE_KEYS};
use tasqx_core::ApiError;

use crate::sugar::parsed::ParseContext;
use crate::CLEARABLE;

/// Judge a word that is about to become title text.
pub(super) fn check_title_word(ctx: ParseContext, word: &str) -> Result<(), ApiError> {
    match ctx {
        ParseContext::Modify => refuse_lost_field(word),
        ParseContext::Add => {
            warn_declined_key(word);
            Ok(())
        }
    }
}

/// Refuse a word of a new title that is a mistyped field: `status:done` (#156),
/// or a key whose value is missing or stands after a space, as `due:` and
/// `due: friday` (D385).
fn refuse_lost_field(word: &str) -> Result<(), ApiError> {
    let word = word.trim();
    if let Some(ident) = declined_key_shape(word) {
        return Err(unrecognised_modify_field(word, ident));
    }
    match VALUE_KEYS.iter().find(|(spelling, _)| *spelling == word) {
        Some((_, key)) => Err(empty_field(word, field_of(*key))),
        None => Ok(()),
    }
}

/// Refuse a whole new title that is a slip: task numbers, a lone `field:` or a
/// lone `+` (D385).
pub(super) fn refuse_mistaken_title(title: &str) -> Result<(), ApiError> {
    let title = title.trim();
    if let Some(numbers) = task_numbers(title) {
        let numbers = numbers.join(" ");
        return Err(ApiError::bad_request(format!(
            "`{title}` would become the title — to change those tasks too, write the numbers \
             right after the first one and without quotes: `tasqx modify <ref> {numbers} …`. If \
             this was meant as the new title, add a word to it."
        )));
    }
    if title == "+" {
        return Err(ApiError::bad_request(
            "a bare `+` names no tag — write the tag after it, as `+api`; \
             `tasqx untag <ref> <tag>` takes one off",
        ));
    }
    let Some(ident) = title.strip_suffix(':').filter(|i| is_field_name(i)) else {
        return Ok(());
    };
    let ident = ident.to_lowercase();
    refuse_lost_field(&format!("{ident}:"))?;
    Err(match CLEARABLE.iter().find(|field| **field == ident) {
        Some(field) => empty_option_field(title, field),
        None => unrecognised_modify_field(title, &ident),
    })
}

/// The numbers in a text of nothing but task numbers: `3`, `#3`, `3 4` or `3,4`.
fn task_numbers(text: &str) -> Option<Vec<&str>> {
    let numbers: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(|part| part.strip_prefix('#').unwrap_or(part))
        .collect();
    let digits = |n: &&str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    (!numbers.is_empty() && numbers.iter().all(digits)).then_some(numbers)
}

fn is_field_name(ident: &str) -> bool {
    !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
}

/// The field that `--clear` takes for a sugar key.
fn field_of(key: ValueKey) -> &'static str {
    match key {
        ValueKey::Project => "project",
        ValueKey::Due => "due",
        ValueKey::Scheduled => "scheduled",
        ValueKey::Wait => "wait",
        ValueKey::Repeat | ValueKey::Every => "recurrence",
        ValueKey::Remind => "remind",
        ValueKey::Estimate => "estimate",
    }
}

fn empty_field(word: &str, field: &str) -> ApiError {
    ApiError::bad_request(format!(
        "`{word}` has no value, and would become part of the title — to remove the value, run \
         `tasqx modify <ref> --clear {field}`; to set one, write it straight after the colon. If \
         this was meant as title text, put the whole title in quotes."
    ))
}

/// [`empty_field`] for a field without a sugar key, where a value after the
/// colon would be refused too.
fn empty_option_field(word: &str, field: &str) -> ApiError {
    let option = match field {
        "recurrence" => "repeat".to_string(),
        other => other.replace('_', "-"),
    };
    ApiError::bad_request(format!(
        "`{word}` has no value, and would become the title — to remove the value, run \
         `tasqx modify <ref> --clear {field}`; to set one, use `--{option}`."
    ))
}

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

/// #139/D108: `add` keeps D45's fall-through, because it has no earlier title
/// that a typo could destroy. So `note:`, a Windows path or a ratio is stored as
/// typed, and a word that looks like sugar only gets a warning.
fn warn_declined_key(word: &str) {
    if let Some(ident) = declined_key_shape(word) {
        eprintln!("{}", declined_key_warning(word, ident));
    }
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
