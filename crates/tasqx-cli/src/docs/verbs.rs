//! What the guide says about the command line, as tables the drift guards read.

#[cfg(test)]
mod tests;

/// The verb table the Commands page renders: `(verb, aliases, method)`.
///
/// This is the single source — the page is generated from it and
/// [`documented_verbs`] reads it, so there is no parallel list to fall out of
/// sync. Order is reading order, not clap's.
///
/// **There is deliberately no "what it does" column.** There used to be, and it
/// was a second hand-written prose description of every verb sitting next to
/// [`crate::docs::cmddoc::CmdDoc::summary`] — the one `tasqx <verb> -h` prints — with
/// nothing comparing them. They had already diverged in wording on most rows
/// (`init` read "Create a project." here and "Create a project — just a name, no
/// folder." under `-h`), and nothing could ever have caught a divergence in
/// *meaning*: the guide and the terminal simply describing the same verb
/// differently is not a state any test can distinguish from correct.
///
/// A guard comparing the two would have had to accept "merely consistent",
/// which is unassertable prose-equivalence. So the column is gone and the page
/// renders [`crate::docs::cmddoc`]'s summary instead. One string per verb, used by
/// both surfaces, with no second copy left to drift.
pub(super) const VERBS: [(&str, &str, &str); 60] = [
    ("init", "—", "project.create"),
    ("use", "—", "project.use"),
    ("archive", "—", "project.archive"),
    ("unarchive", "—", "project.unarchive"),
    ("add", "<code>a</code>, <code>new</code>", "task.add"),
    (
        "modify",
        "<code>mod</code>, <code>m</code>, <code>edit</code>",
        "task.modify",
    ),
    ("list", "<code>ls</code>, <code>l</code>", "task.list"),
    ("agenda", "<code>ag</code>, <code>cal</code>", "task.list"),
    ("next", "—", "task.next"),
    (
        "dashboard",
        "<code>dash</code>",
        "task.list + report.summary + project.list + event.list",
    ),
    (
        "pick",
        "<code>p</code>, <code>fzf</code>",
        "task.list + task.get + task.start",
    ),
    (
        "work",
        "—",
        "task.brief + task.claim + task.start + task.stop + task.release",
    ),
    ("hook", "—", "— (no store)"),
    ("show", "<code>get</code>", "task.get"),
    ("why", "—", "task.get"),
    ("start", "<code>s</code>", "task.start"),
    ("stop", "<code>st</code>", "task.stop"),
    ("claim", "—", "task.claim"),
    ("release", "—", "task.release"),
    ("adjust", "—", "task.adjust_tracked"),
    (
        "done",
        "<code>d</code>, <code>x</code>, <code>complete</code>",
        "task.done",
    ),
    (
        "cancel",
        "<code>delete</code>, <code>del</code>, <code>rm</code>",
        "task.cancel",
    ),
    ("reopen", "—", "task.reopen"),
    ("triage", "—", "task.triage_list"),
    ("accept", "—", "task.triage"),
    ("decline", "—", "task.triage"),
    ("duplicate", "—", "task.triage"),
    ("undo", "<code>u</code>", "event.revert"),
    ("history", "—", "event.list"),
    (
        "annotate",
        "—",
        "annotation.add + annotation.update + annotation.move",
    ),
    ("unannotate", "—", "annotation.remove"),
    ("tag", "—", "tag.add"),
    ("untag", "—", "tag.remove"),
    ("dep", "—", "dependency.add"),
    ("undep", "—", "dependency.remove"),
    ("projects", "—", "project.list"),
    ("brief", "—", "task.brief"),
    ("check", "—", "check.add + check.set + check.remove"),
    ("git", "—", "git.event"),
    ("report", "—", "report.summary + report.outcomes"),
    ("chart", "—", "event.list"),
    ("theme", "—", "— (no store)"),
    ("config", "—", "— (registry + core.capabilities)"),
    (
        "memory",
        "—",
        // The suffix list is read as `memory.<suffix>` by the API reference's
        // verb map (#647), so `import` belongs in it: `tasqx memory import` is
        // the ONLY way to reach `memory.import`, and leaving it out printed
        // "no verb reaches this method" under the one method whose documented
        // use is a command line.
        "memory.search + get/add/remove/list/update + memory.import + memory.refresh",
    ),
    ("note", "—", "note.add + get/update/remove/promote"),
    ("notes", "—", "note.list"),
    // `token.add` spelled whole, not as a `/add` suffix: its object is the
    // singular `token`, and a suffix would expand against `tokens`.
    ("tokens", "—", "tokens.recompute + token.add"),
    ("export", "—", "store.export"),
    ("import", "—", "store.import"),
    ("sync", "—", "store.import + store.export"),
    ("api", "—", "(any)"),
    ("daemon", "—", "(serves all)"),
    ("watch", "—", "task.list + push"),
    ("board", "—", "task.list + push + lifecycle verbs"),
    ("mcp", "—", "memory.rulings + (subset)"),
    ("setup", "—", "— (no store)"),
    ("docs", "—", "— (no store)"),
    ("manual", "<code>man</code>", "— (no store)"),
    ("about", "—", "— (no store)"),
    ("completions", "—", "— (no store)"),
];

/// The CLI verbs this guide documents — read straight off the rendered table.
/// Test-only: the page renders from [`VERBS`] directly, so this exists purely to
/// let the drift guard compare that same table against clap.
#[cfg(test)]
pub(super) fn documented_verbs() -> Vec<&'static str> {
    VERBS.iter().map(|(v, _, _)| *v).collect()
}

/// The one-line description of `verb`, taken from the terminal command registry
/// so the guide and `tasqx <verb> -h` cannot disagree.
///
/// Falls back to the empty string rather than panicking: a missing entry is
/// already a hard test failure in `html_verbs_agree_with_cmddoc`, and the
/// generator has no business aborting `tasqx docs` over a documentation gap.
pub(super) fn verb_summary(verb: &str) -> &'static str {
    crate::docs::cmddoc::find(verb)
        .map(|d| d.summary)
        .unwrap_or("")
}

/// The fields `modify --clear` accepts. Asserted equal to `crate::CLEARABLE`.
pub const DOCUMENTED_CLEAR_FIELDS: [&str; 10] = [
    "project",
    "priority",
    "due",
    "scheduled",
    "wait",
    "remind",
    "recurrence",
    "estimate",
    "tracked",
    "budget_tokens",
];

/// The global-flags table the Commands page renders: `(flag, effect)`.
///
/// Single source, same reason as [`VERBS`]. These four hang off the top-level
/// `Cli`, so `cmddoc`'s per-verb flag guard is structurally blind to them —
/// this table is their one documented home, and the sibling guard in `cmddoc`
/// binds it to clap's own global argument list, both directions.
pub(crate) const GLOBAL_FLAGS: [(&str, &str); 5] = [
    (
        "<code>--json</code>",
        "Print the raw JSON API result instead of the human table.",
    ),
    (
        "<code>--theme &lt;name&gt;</code>",
        "Override the theme (<code>slate</code>, the default, <code>slate-light</code>, <code>nord</code>, <code>gruvbox</code>, <code>dracula</code>, <code>solarized</code>, <code>mono</code>, or a user file). Beats <code>$TASQX_THEME</code> and the config.",
    ),
    (
        "<code>--socket &lt;addr&gt;</code>",
        "Socket / named pipe of a daemon. Overrides <code>$TASQX_SOCK</code>. Refused by <code>api</code>, <code>mcp serve</code>, <code>chart</code> and <code>report --html</code>, which open the store in-process and cannot honour it (D73).",
    ),
    (
        "<code>--no-daemon</code>",
        "Never route through a daemon; always run in-process. The escape hatch for scripts.",
    ),
    (
        "<code>--help</code>, <code>--version</code>",
        "The source of truth for this page.",
    ),
];

/// The `add` flag/sugar table the Commands page renders: `(flag, sugar, notes)`.
///
/// Single source, same reason as [`VERBS`]. The sugar column is the one place
/// a reader learns every colon-key alias, and it is bound to the parser's own
/// key table (`sugar::VALUE_KEYS`) the same way the `--clear` list is bound to
/// `crate::CLEARABLE` — because an alias the parser gains and no page names is
/// invisible, and one the parser drops leaves the page teaching a spelling
/// that silently lands in the title.
pub(super) const ADD_FIELDS: [(&str, &str, &str); 9] = [
    (
        "<code>--project &lt;p&gt;</code>",
        "<code>project:</code>, <code>proj:</code>",
        "Free-form dotted name.",
    ),
    (
        "<code>--priority &lt;p&gt;</code> / <code>-p</code>",
        "<code>!high</code>, <code>!h</code>",
        "<code>H</code>, <code>M</code>, <code>L</code> (or high/medium/low).",
    ),
    (
        "<code>--tag &lt;t&gt;</code> / <code>-t</code>",
        "<code>+tag</code>",
        "Repeatable.",
    ),
    (
        "<code>--due &lt;d&gt;</code>",
        "<code>due:</code>",
        "<a href=\"#scheduling\">Natural language</a>.",
    ),
    (
        "<code>--scheduled &lt;d&gt;</code>",
        "<code>scheduled:</code>, <code>sched:</code>",
        "When you plan to start.",
    ),
    (
        "<code>--wait &lt;d&gt;</code>",
        "<code>wait:</code>",
        "Hide in the backlog until then.",
    ),
    (
        "<code>--repeat &lt;r&gt;</code>",
        "<code>repeat:</code>, <code>every:</code>, <code>recur:</code>",
        "<a href=\"#scheduling\">Recurrence rule</a>.",
    ),
    (
        "<code>--remind &lt;r&gt;</code>",
        "<code>remind:</code>",
        "<a href=\"#reminders\">Offset or absolute</a>.",
    ),
    (
        "<code>--estimate &lt;e&gt;</code> / <code>-e</code>",
        "<code>est:</code>, <code>estimate:</code>",
        "<code>4h</code>, <code>90m</code>, <code>1h30m</code>, <code>2d</code>, or ISO <code>PT4H</code>.",
    ),
];
