//! The dispatch methods that have no MCP tool, each with the reason.

/// Every dispatch method that deliberately has **no** MCP tool, and why.
///
/// The MCP surface drifted into additive-only without anybody deciding it: of
/// the methods `dispatch::PARAMS` carries, the ones that had quietly gone
/// unexposed were, with the exception of the internal ones, the corrective or
/// destructive half of a pair whose other half was reachable. An agent could
/// tag and not untag, block and not unblock, close and not reopen, write a
/// memory and not retract it. Nobody chose that; it accumulated, because
/// exposing a tool was a decision and NOT exposing one was silence.
///
/// This table is what turns the silence into a decision. `every_dispatch_method_is_exposed_or_listed_here`
/// asserts it against [`tool_specs`] in both directions, so a new method must
/// either ship a tool or land here with a reason, and an entry that stops being
/// true fails the build rather than sitting as a stale note.
///
/// A reason is not a formality. "Nobody asked for it" is a fine reason and is
/// written as such; what is not allowed is an omission with nothing beside it.
pub(super) const UNEXPOSED_METHODS: &[(&str, &str)] = &[
    // D238
    (
        "task.triage_list",
        "`tasqx_list_tasks` with `status:triage` gives an agent the same tasks. \
         Answering them is for a person.",
    ),
    (
        "core.capabilities",
        "`initialize` and `tools/list` already tell a client what the server can do.",
    ),
    // D63
    (
        "event.list",
        "The log can be very long, and this method cannot give it in pages.",
    ),
    // D54
    (
        "event.revert",
        "It takes back the last change, and an agent cannot see beforehand which one \
         that is.",
    ),
    // D394
    (
        "event.redo",
        "It does again what an `undo` took back, and an agent has no `undo`.",
    ),
    // D393
    (
        "task.bulk",
        "An agent finishes a task with the checks it proved and a note of its own, and \
         cannot undo a call that changed too much.",
    ),
    // D390
    (
        "event.steps",
        "It lists what `event.revert` can take back, and no agent can call that.",
    ),
    // D239
    (
        "git.event",
        "A script or a git hook that sees the pull request reports it. An agent finishes \
         a task with `tasqx_complete_task`.",
    ),
    // D160
    (
        "graph.query",
        "It is for drawing a graph. An agent finds the same documents, notes and tasks \
         with `tasqx_search_memory` and `tasqx_get_task`.",
    ),
    // D160
    (
        "link.add",
        "A link is made by a person. tasqx already finds related documents and tasks by \
         itself.",
    ),
    (
        "link.list",
        "No agent has needed it. `graph.query` shows what is linked to a task.",
    ),
    // D160
    (
        "link.remove",
        "A link is made by a person, so a person removes it.",
    ),
    (
        "memory.import",
        "It reads files on the computer where tasqx runs. An agent adds a document with \
         `tasqx_memory`.",
    ),
    // D180
    (
        "memory.refresh",
        "The server does this by itself for the documents you imported.",
    ),
    // D306, D332
    (
        "memory.rulings",
        "An agent already gets these in `initialize` and in the `session` prompt.",
    ),
    (
        "otlp.status",
        "It checks the token receiver of the daemon, which is for the person who set it \
         up.",
    ),
    // D215
    (
        "project.archive",
        "Putting a project away is for you to decide.",
    ),
    // D215
    (
        "project.unarchive",
        "Bringing a project back is for you to decide.",
    ),
    // D22
    (
        "project.use",
        "It would change your default project. An agent names the project when it adds a \
         task.",
    ),
    (
        "reminder.fire",
        "The daemon uses it to mark a reminder as sent, so that you get it only once.",
    ),
    // D63, D66
    (
        "store.export",
        "It answers with all your data at once, which is too much for an agent to read.",
    ),
    (
        "store.import",
        "It can replace many tasks at once, and nobody would see beforehand which.",
    ),
    // D201, D379, D380
    (
        "sync.automatic",
        "Whether your computer syncs by itself is for you to decide.",
    ),
    (
        "sync.start",
        "Sending your tasks to another place is for you to decide.",
    ),
    (
        "sync.status",
        "It is about the copy that your computers share, which you set up and look after.",
    ),
    // D99, D375
    (
        "token.remove",
        "It takes away any count, also a measured one and one of another agent. An agent \
         corrects its own count with `tasqx_work`, action `add_tokens` and `correct`.",
    ),
    (
        "tokens.recompute",
        "It goes through the whole history, which is maintenance and not part of a task.",
    ),
];

/// The methods deliberately left off the tool surface, as `(method, why)`.
///
/// Public for the same reason [`tool_roster`](super::tool_roster) is: the guards that hold this
/// decision still live outside the module that makes it. It is also the honest
/// answer to "why can't the agent do X" — the reasons are written for a reader,
/// not for a compiler.
pub fn unexposed_methods() -> &'static [(&'static str, &'static str)] {
    UNEXPOSED_METHODS
}
