//! The words of `tasqx tag` and `untag`, as stored tags.

use tasqx_core::ApiError;

/// The tag names a `tasqx tag` / `tasqx untag` argument list denotes.
///
/// The `+` is optional here, and a word without it is the tag itself: on
/// `tag`/`untag` the positional has no title to fall through to, so
/// `tasqx tag 42 api` and `tasqx tag 42 +api` name one tag, and both are
/// spellings a user will reach for.
///
/// Three departures from the sugar path, all because there is no title here:
///
///  * A phone number after the `+` IS a tag. `untag` has to reach the ones that
///    were stored before D385 kept them in the title.
///  * A bare `+` is **refused**, naming the word. C6's rule sends a token the
///    sugar declines to the TITLE, which is why `tasqx add "Display + Error"`
///    keeps its `+`. There is nowhere for it to go on this verb, so the choices
///    are a refusal or a silent deletion, and a silently deleted argument on a
///    write is the failure this repository keeps paying for.
///  * The empty string is refused for the same reason, rather than reaching the
///    core to come back as "`tags` contains an empty string" — which is true but
///    does not say which of the words the shell handed over was empty.
///
/// Names come back in the core's stored spelling (D172), and duplicates
/// collapse, exactly as they do in `parse_add`: `tag 42 api API` is one tag,
/// and the order the user typed is preserved.
pub fn tag_arguments(words: &[String]) -> Result<Vec<String>, ApiError> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let name = match word.starts_with('+') {
            true => word
                .strip_prefix('+')
                .filter(|t| !t.is_empty())
                .ok_or_else(|| {
                    ApiError::bad_request(
                        "a bare `+` names no tag — write the tag after it, as `+api` or `api`",
                    )
                })?,
            false => word.as_str(),
        };
        out.push(name.to_string());
    }
    checked_tags(out)
}

/// `names` in the core's spelling (D172), so the echo marks the tag that was
/// stored, or the refusal that `tag.add` would give.
pub(crate) fn checked_tags(names: Vec<String>) -> Result<Vec<String>, ApiError> {
    if names.iter().any(String::is_empty) {
        return Err(ApiError::bad_request(
            "an empty tag name was given — drop the argument rather than passing \"\"",
        ));
    }
    tasqx_core::storage::normalize_tags(names)
}

#[cfg(test)]
mod tests;
