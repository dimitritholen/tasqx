//! Which captured screens a command's page shows, and the command that made
//! each.

/// The capture manifest, embedded so the command shown above a screen is the
/// command that was captured.
///
/// Typing it beside the fixture name instead would be a second copy of an
/// argument list — and the copies would differ in exactly the interesting case,
/// where the example in `cmddoc` acts on task 1 and the capture acts on the
/// demo store's task 51. A screen must never be labelled with a command that
/// did not produce it.
const MANIFEST: &str = include_str!("../../../docs-fixtures/manifest.tsv");

/// Which captured screen illustrates which example: `(verb, example, fixture)`.
///
/// The middle column is the `cmddoc` example the screen stands for, and it is
/// what keeps the right-hand column from repeating a command the screen below
/// already shows. It is not the command that is rendered — that comes from the
/// manifest — so the two may differ, which they usually do: a capture runs
/// against the demo store and an example is written for a reader's own.
///
/// Guarded three ways by [`tests::example_screens_name_real_fixtures_and_real_examples`]:
/// the fixture exists, the `(verb, example)` pair is a real `COMMAND_REF`
/// example, and the captured command really is a run of that verb.
pub(super) const EXAMPLE_SCREENS: &[(&str, &str, &str)] = &[
    ("init", "tasqx init keuken-verbouwen", "init-echo"),
    ("add", "tasqx add Buy milk", "add-echo"),
    (
        "modify",
        "tasqx modify 42 due:friday !high est:4h",
        "modify-echo",
    ),
    ("modify", "tasqx modify 42 43 --priority L", "modify-several"),
    ("modify", "tasqx modify +ci --priority L", "modify-question"),
    ("modify", "tasqx modify +ops --move-due 1w", "modify-move-due"),
    ("list", "tasqx list", "list"),
    ("agenda", "tasqx agenda", "agenda"),
    ("next", "tasqx next", "next"),
    ("dashboard", "tasqx dashboard", "dashboard"),
    ("pick", "tasqx pick", "pick"),
    ("show", "tasqx show 1", "show"),
    ("why", "tasqx why 1", "why"),
    ("history", "tasqx history 1", "history"),
    ("undo", "tasqx undo --list", "undo-list"),
    ("start", "tasqx start 1", "start-echo"),
    ("stop", "tasqx stop 1", "stop-echo"),
    ("claim", "tasqx claim 12 --holder builder-2", "claim-echo"),
    (
        "adjust",
        "tasqx adjust 1 -2h25m --reason 'idle gap'",
        "adjust-echo",
    ),
    ("done", "tasqx done 1", "done-echo"),
    ("done", "tasqx done 1 3", "done-several"),
    ("done", "tasqx done 44-49", "done-question"),
    ("cancel", "tasqx cancel 1", "cancel-echo"),
    ("reopen", "tasqx reopen 1", "reopen-echo"),
    ("triage", "tasqx triage", "triage"),
    ("accept", "tasqx accept 12", "accept-echo"),
    (
        "decline",
        "tasqx decline 12 --reason \"out of scope for this release\"",
        "decline-echo",
    ),
    ("duplicate", "tasqx duplicate 12 --of 7", "duplicate-echo"),
    (
        "annotate",
        "tasqx annotate 1 Called the plumber, waiting on a quote",
        "annotate-echo",
    ),
    ("tag", "tasqx tag 1 api release", "tag-echo"),
    ("untag", "tasqx untag 1 api", "untag-echo"),
    ("dep", "tasqx dep 2 1", "dep-echo"),
    ("undep", "tasqx undep 2 1", "undep-echo"),
    ("use", "tasqx use keuken-verbouwen", "use-echo"),
    ("archive", "tasqx archive keuken-verbouwen", "archive-echo"),
    ("projects", "tasqx projects", "projects"),
    (
        "check",
        "tasqx check add 1 the notes name every breaking change",
        "check-echo",
    ),
    (
        "git",
        "tasqx git event merged --branch task/42-pricing --pr https://github.com/acme/web/pull/7 --sha 4f9c2e1",
        "git-echo",
    ),
    ("brief", "tasqx brief 1", "brief"),
    ("report", "tasqx report", "report"),
    ("chart", "tasqx chart burndown --days 30", "chart-burndown"),
    ("theme", "tasqx theme list", "theme-list"),
    ("config", "tasqx config list", "config-list"),
    ("memory", "tasqx memory list", "memory-list"),
    ("memory", "tasqx memory search blue-green", "memory-search"),
    ("note", "tasqx note try the new tracing exporter", "note-echo"),
    ("notes", "tasqx notes", "notes"),
    (
        "api",
        "tasqx api <<< '{\"tasqx\":\"1\",\"id\":\"1\",\"method\":\"task.list\",\"params\":{}}'",
        "api-task-list",
    ),
    ("manual", "tasqx manual", "manual"),
];

/// The command a fixture was captured from, read out of the manifest.
///
/// Panics when the name is not a row, which is the same build-time mistake
/// [`term_screen`] panics on and which the guard below catches first.
pub(in crate::docs) fn screen_cmd(name: &str) -> String {
    for line in MANIFEST.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let row: Vec<&str> = line.split('\t').collect();
        if row.first() != Some(&name) {
            continue;
        }
        let args = row.get(4).copied().unwrap_or_default();
        let stdin = row.get(6).copied().unwrap_or("-");
        return match stdin {
            "-" => format!("tasqx {args}"),
            body => format!("echo '{body}' | tasqx {args}"),
        };
    }
    panic!("no row named {name:?} in docs-fixtures/manifest.tsv")
}
