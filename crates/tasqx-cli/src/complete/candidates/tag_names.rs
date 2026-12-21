//! Tag names, for every argument whose value is one, and for `+` and `-`.

use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use serde_json::{json, Value};

use super::shell_word::{deliverable_as_one_word, standalone_word};
use super::MAX_VALUE_CANDIDATES;

/// Tag names, for every argument whose value IS a tag name.
///
/// Its existence is not optional once `sugar_words` answers `+<TAB>`. Leaving
/// `--tag` silent while the `+` one positional away offered the whole vocabulary
/// was precisely the shape this module argues against elsewhere — a surface that
/// serves most of its prefixes looks finished, so nobody goes looking for the
/// one it drops.
///
/// # Why this one is a COMPLETER and `projects` is not
///
/// The obvious shape is `projects`'s — a flag value is the whole word with no
/// prefix grammar of its own, so the engine's own filter should be the right
/// filter. It was tried and MEASURED, and it reinstated the bug this module had
/// just removed one surface over. An `ArgValueCandidates` is filtered by the
/// engine AFTER the provider returns, so the cap has to be applied first, and on
/// a store with 252 distinct tags `--tag zeb<TAB>` answered nothing while
/// `+zeb<TAB>` answered `+zebra`: the two hundred alphabetically-first tags used
/// up the whole menu before the word was consulted.
///
/// That is tolerable for projects and not for tags, and the difference is how
/// many there plausibly are. Two hundred projects is not a store this tool has
/// seen. Two hundred tags is an ordinary year of use, which is exactly why
/// [`tag_names`] sends no `limit` — a cap that drops TAGS is a wrong answer
/// rather than a shorter one, and moving it from the read to the menu does not
/// change that.
///
/// So this seam takes the partial word and filters before capping, like
/// `prefixed` does. Built through [`super::escaped_word_completer`] for the
/// reason `sugar_words` is: `--tag`'s value is never escaped today (`add` and
/// `modify` are not filter commands, and the pre-pass steps over flag values in
/// the ones that are), the restore is a no-op without a sentinel, and the
/// wrapper is the shape this module has committed to for anything handed a raw
/// word.
pub(crate) fn tags() -> ArgValueCompleter {
    super::escaped_word_completer(tag_candidates)
}

fn tag_candidates(typed: &str) -> Vec<CompletionCandidate> {
    tag_names()
        .into_iter()
        .filter(|name| standalone_word(name) && name.starts_with(typed))
        .take(MAX_VALUE_CANDIDATES)
        .map(CompletionCandidate::new)
        .collect()
}

/// The one `task.list` read, shared by [`tags`] and the `+` arm of
/// `sugar_words`, gathered from the `tags` field `task.list` rows already carry.
///
/// **No `tag.list` API method, deliberately (D50).** A shell callback is not a
/// reason to widen a contract surface that is being narrowed, and there is
/// nothing to widen it for: every tag that exists is on some task, so the rows
/// hold the whole vocabulary already.
///
/// **No `limit`, unlike the task-id provider, and the asymmetry is the point.**
/// A cap on task ids drops the least urgent ids from a menu, and the ids that
/// remain are still ids. A cap on the rows here would drop TAGS — silently,
/// and by which tasks happened to sort first, so `+api<TAB>` would find nothing
/// on a store whose api-tagged tasks are all old. That is a wrong answer rather
/// than a shorter one. The projection is what makes the unbounded read
/// affordable: `fields: ["tags"]` ships one small array per row instead of every
/// column, and the 150 ms budget still governs the whole thing.
pub(super) fn tag_names() -> Vec<String> {
    super::lookup(|backend| {
        backend
            .call("task.list", &json!({ "filter": "", "fields": ["tags"] }))
            .ok()
    })
    .map(|result| tags_from(&result))
    .unwrap_or_default()
}

/// The pure half of [`tag_names`]: every distinct tag on any row, sorted.
///
/// Sorted because the rows arrive in whatever order `task.list` produced and a
/// menu whose order changes when an unrelated task is touched is a menu nobody
/// can build muscle memory against. Deduplicated because a tag on forty tasks is
/// one tag.
pub(super) fn tags_from(result: &Value) -> Vec<String> {
    let Some(rows) = result.get("tasks").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut tags: Vec<String> = rows
        .iter()
        .filter_map(|row| row.get("tags")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter(|tag| deliverable_as_one_word(tag))
        .map(str::to_string)
        .collect();
    tags.sort_unstable();
    tags.dedup();
    // NOT capped here. The cap belongs after the user's prefix has been applied
    // ([`prefixed`]), and truncating the sorted vocabulary first is the defect
    // this function's own doc argues against one paragraph up: it reinstates the
    // silent tag loss that sending no `limit` was chosen to avoid, merely
    // ordering it alphabetically instead of by row order. Measured on a store
    // with 251 tags: `+api<TAB>` answered nothing while an api-tagged task sat
    // in the store, because `api` sorted past the two-hundredth name.
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tags come off the rows `task.list` already returns: distinct, sorted, and
    /// filtered by the same rule project names are.
    #[test]
    fn tags_are_gathered_deduplicated_and_sorted() {
        let got = tags_from(&json!({
            "count": 3,
            "tasks": [
                { "tags": ["docs", "api"] },
                { "tags": ["api", "needs paint"] },
                { "tags": [] },
                { "title": "a row with no tags key at all" },
                { "tags": "not an array" },
            ]
        }));
        assert_eq!(got, ["api", "docs"]);
        assert!(tags_from(&Value::Null).is_empty());
    }
}
