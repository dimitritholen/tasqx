//! The exit codes, on the page about scripting.

use crate::docs::{grid, term};

/// The exit codes, which `the_errors_table_exit_column_matches_the_code_mapping`
/// holds to the engine's own mapping.
pub(in crate::docs) fn exit_codes() -> String {
    let rows = [
        ("0", "Success."),
        ("1", "<code>internal</code>, or a failure beneath the request: the store could not be opened, a local write failed, or <code>watch</code> had no daemon to follow."),
        ("2", "<code>bad_request</code>: a bad value, a date that does not parse, options that contradict each other."),
        ("4", "<code>not_found</code>: no such task, project or reference."),
        ("5", "<code>conflict</code>: a lost <code>--expected-rev</code> race, a lifecycle rule, or a store another writer kept locked past the busy timeout. Try again once it finishes."),
        ("6", "<code>unsupported_version</code>: the <code>tasqx</code> major you sent is not this build's."),
    ];
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|(code, means)| vec![format!("<code>{code}</code>"), (*means).to_string()])
        .collect();
    let example = term::snippet(
        "tasqx modify 1 --expected-rev 1 -p H ; echo \"exit=$?\"",
        "error [conflict]: expected_rev 1 but task is at rev 2\nexit=5",
    );
    format!("{}{example}", grid::table(&["Code", "Meaning"], &rows))
}
