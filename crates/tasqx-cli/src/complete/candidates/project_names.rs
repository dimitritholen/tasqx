//! Project names, for every argument whose value is one, and for `project:`.

use clap_complete::engine::{ArgValueCandidates, CompletionCandidate};
use serde_json::{json, Value};

use super::shell_word::{deliverable_as_one_word, standalone_word};
use super::MAX_VALUE_CANDIDATES;

/// Project names, for every argument whose value IS a project name.
///
/// An [`ArgValueCandidates`] rather than an `ArgValueCompleter`, and the
/// choice is not stylistic. This is a fixed list with no prefix grammar of its
/// own: the whole word is the value, so the engine's own filter
/// (`complete_custom_arg_value`: `retain(|c| c.starts_with(value))`) is exactly
/// the right filter, and writing a second one here would be a second thing to
/// get wrong. The seam that must NOT be used this way is a positional the argv
/// pre-pass escapes into — there the engine filters against the sentinel — and
/// `complete::escaping_drift` fails the build for one. No `--project` and no
/// `use` positional is such a place: `--project`'s value is stepped over by the
/// pre-pass (`argv::prepass` reads clap's arg table to find flag values), and
/// `use` is not a filter command at all.
///
/// Archived projects are excluded, and the reason is what the RECEIVING command
/// does rather than what `project.list` defaults to: `add`, `modify`, `use` and
/// `archive` all refuse an archived project outright
/// (`engine/project_lookup.rs`, `engine/projects.rs`), so offering one would be
/// a menu entry whose only outcome is an error. It is also the set `tasqx projects` shows, so the shell
/// and the tool answer "which projects are there" the same way.
///
/// `archive` is the fifth attachment site, and it briefly WAS an exception to
/// that sentence: `project.archive` used to set `archived = 1` again and answer
/// ok, so its menu entries would have been no-ops rather than errors. It now
/// refuses with `conflict` like its siblings (D22), which is why this paragraph
/// no longer carves it out — recorded rather than deleted, because the reason
/// the narrow set is right here changed, and a reader comparing this comment to
/// an older revision should find the change explained instead of silent.
///
/// A command that ACCEPTS an archived project therefore needs the other
/// constructor — see [`projects_including_archived`]. Splitting them rather than
/// widening this one keeps each attachment site offering exactly what it takes.
pub(crate) fn projects() -> ArgValueCandidates {
    ArgValueCandidates::new(|| project_candidates(false))
}

/// [`projects`] plus the archived ones, for a command that genuinely accepts one.
///
/// `chart burndown --project` is the only such site today, and it is a READ:
/// `tasqx chart burndown --project oldstuff` charts an archived project and
/// exits 0. Serving it the narrow set made completion offer LESS than the
/// command accepts — an under-offer rather than a wrong answer, but the kind
/// that looks like the project no longer exists.
///
/// #663/D173: `--project` also composes into `chart`'s own filter-DSL
/// positional now (`project:<name>` says the same thing and, unlike the
/// flag, combines with a second predicate), so `filter_candidates`'s own
/// `Vocabulary::Project` arm answers `project:<TAB>` there and already
/// serves `project_names(true)` for the identical reason. This constructor
/// is kept for the flag itself, which a review finding on this same task
/// restored rather than removing (a breaking CLI change the ruling did not
/// ask for).
pub(crate) fn projects_including_archived() -> ArgValueCandidates {
    ArgValueCandidates::new(|| project_candidates(true))
}

/// The whole-word surface, so two things happen here that the sugar arm does not
/// want: a name that would be read as a flag is dropped ([`standalone_word`]),
/// and the cap is applied BEFORE any prefix, because the engine does its
/// filtering after this function has returned and there is nowhere later to put
/// it. That asymmetry with `prefixed` is real and is recorded on
/// [`MAX_VALUE_CANDIDATES`]; it is the one place a name can be cut off without
/// the user's prefix having been consulted.
fn project_candidates(include_archived: bool) -> Vec<CompletionCandidate> {
    project_names(include_archived)
        .into_iter()
        .filter(|name| standalone_word(name))
        .take(MAX_VALUE_CANDIDATES)
        .map(CompletionCandidate::new)
        .collect()
}

/// The one `project.list` read, shared by [`projects`] and the `project:` arm of
/// `sugar_words` so the two can never offer different sets for one value type.
pub(super) fn project_names(include_archived: bool) -> Vec<String> {
    super::lookup(move |backend| {
        backend
            .call(
                "project.list",
                // Explicit rather than omitted, exactly as `task_id_candidates`
                // spells its empty filter: this is the decision above, written
                // where a reader can disagree with it, not a forgotten param.
                &json!({ "include_archived": include_archived }),
            )
            .ok()
    })
    .map(|result| project_names_from(&result))
    .unwrap_or_default()
}

/// The pure half of [`project_names`]: one `project.list` envelope to the names
/// a shell can actually deliver.
///
/// Split from the call for the same reason `from_rows` is — the filtering is
/// where the decisions live, and they are testable without a store, a socket or
/// a budget.
fn project_names_from(result: &Value) -> Vec<String> {
    let Some(rows) = result.get("projects").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| row.get("name")?.as_str())
        .filter(|name| deliverable_as_one_word(name))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mapping from `project.list`'s envelope, including the one filter that
    /// is a decision rather than plumbing.
    #[test]
    fn project_rows_become_names_and_unquotable_ones_do_not() {
        let got = project_names_from(&json!({
            "count": 4,
            "projects": [
                { "id": "a", "name": "work", "archived": false, "default": true },
                { "id": "b", "name": "work.api", "archived": false, "default": false },
                // A shell would split this into two words and file the task
                // under `home`; see `deliverable_as_one_word`.
                { "id": "c", "name": "home renovation", "archived": false, "default": false },
                { "id": "d", "archived": false, "default": false },
            ]
        }));
        assert_eq!(got, ["work", "work.api"]);
    }

    /// A result that is not a project listing yields nothing rather than
    /// unwinding — same promise `from_rows` makes for task ids.
    #[test]
    fn a_result_that_is_not_a_project_listing_yields_nothing() {
        assert!(project_names_from(&json!({ "count": 0 })).is_empty());
        assert!(project_names_from(&Value::Null).is_empty());
        assert!(project_names_from(&json!({ "projects": "nope" })).is_empty());
    }
}
