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
    (
        "task.triage_list",
        "`tasqx_list_tasks` with `status:triage` already lists the inbox for an agent; the \
         filing tool and origin task this adds are for the person settling it (D238).",
    ),
    (
        "core.capabilities",
        "the MCP handshake already answers this question: `initialize` reports the protocol          revision and scope, and `tools/list` reports the surface. A second, differently          shaped capability document is a second thing to keep in sync.",
    ),
    (
        "event.list",
        "the audit log is unbounded and has no paging, so exposing it would repeat the          `task.get` mistake D63 fixed. It needs the same limit/offset treatment before it          can be a tool; no client has asked for it yet.",
    ),
    (
        "event.revert",
        "tasqx has an undo (D54) and an agent cannot reach it, which is the sharpest single          omission on this list. It stays off until the tool can show what it is about to          undo: `event.revert` acts on the last matching event, and its blast radius depends          on store state the calling agent has not read. A destructive one-shot whose effect          the caller cannot see is not a tool, it is a coin flip.",
    ),
    (
        "git.event",
        "a PR event is reported by whatever watched the PR — the land skill reading `gh pr \
         view`, a CI step, a git hook — through `tasqx git event` (D239). An agent that \
         claimed a merge would be reporting a fact it has not seen; it completes a task with \
         `tasqx_complete_task` and cites the merge as evidence.",
    ),
    (
        "graph.query",
        "an agent already reaches the graph's ends: `tasqx_search_memory` returns the docs and \
         annotations the inferred half would match, and `tasqx_get_task` returns a task's notes, \
         checks and dependencies. What `graph.query` adds over those is a LAYOUT — nodes, edges \
         and provenance to draw — and that is a desktop client's question (D160), not something \
         a model gains by reading two hundred node objects into its context.",
    ),
    (
        "link.add",
        "D160's explicit links are a curation surface: an agent proposing edges between docs, \
         tasks and decisions is exactly the noise the graph's inferred half already covers \
         without persisting anything. A link is durable and shows as fact, so it stays a human \
         act until a promotion flow exists for an agent to ask for one.",
    ),
    (
        "link.list",
        "nothing asks for it yet: an agent reaching the graph wants a node's neighbourhood with \
         labels, which is `graph.query`'s job, not a page of endpoint ids it would then have to \
         resolve one by one.",
    ),
    (
        "link.remove",
        "the corrective half of `link.add`, off for the same reason: an agent that cannot write \
         an edge has nothing of its own to retract, and deleting a human's curated link \
         unsupervised is a bigger foot-gun than the gap it closes (`token.remove`'s reasoning).",
    ),
    (
        "memory.import",
        "it takes a batch of documents read off a filesystem, and the filesystem the CLI          reads is not the one an MCP client is on. `memory.add` is the per-document tool          that does reach across the wire.",
    ),
    (
        "memory.refresh",
        "the sweep re-reads the files `memory.import` recorded on THIS machine (D180), and the \
         filesystem an MCP client is on is not that one — `memory.import`'s own reason, one \
         method over. Keeping a server's own docs fresh is the server's job, reached by \
         calling the engine, not an agent's to trigger across the wire.",
    ),
    (
        "memory.rulings",
        "an MCP session already has them: `initialize` and the `session` prompt carry this \
         method's own answer (D306, D332). A tool would send the same bytes again and cost \
         every prompt its `tools/list` entry.",
    ),
    (
        "otlp.status",
        "an operator diagnostic for a machine-local, opt-in receiver (#18) — is telemetry \
         reaching THIS daemon on THIS machine — not a fact about any task an agent is \
         working. `tasqx config store` / a CLI verb is where a human checks it (#222).",
    ),
    (
        "project.archive",
        "retiring a project is a decision about the human's workspace, not about the work.          An agent asked to tidy the project list is being asked to make that decision on          their behalf, and the CLI is where it belongs.",
    ),
    (
        "project.unarchive",
        "the other half of `project.archive`, and for the same reason: whether a project is in \
         rotation is a decision about the human's workspace (D215), and the CLI is where it \
         belongs.",
    ),
    (
        "project.use",
        "ruled out by D22: an agent has `project` on `task.add` and should name it, rather          than silently re-aiming the human's default for every later call, including the          human's own.",
    ),
    (
        "reminder.fire",
        "daemon-internal. Its `reminded` event is a dedupe key and a push surface, not a          thing a client asks for.",
    ),
    (
        "store.export",
        "an agent cannot snapshot what it just wrote, and that is a real gap — but the          payload is the whole store, which is exactly the size problem D63 and D66 spent          two rounds on. It needs a filter and a budget before it is a tool rather than a          way to blow a client's limit in one call.",
    ),
    (
        "store.import",
        "it overwrites, in bulk, from a document nobody has reviewed. The confirmation model          (§7) defers to the host's gate, and a host gate on a call whose diff nobody can see          is not a safeguard.",
    ),
    (
        "token.remove",
        "the corrective half of `token.add` (#210), kept off although its other half is \
         `tasqx_work` `add_tokens` (D167): an \
         agent that reports a wrong count fixes it by reporting the right one, and a removal an \
         agent could reach unsupervised on the ledger a lead reads for budget decisions is a \
         bigger foot-gun than the gap it closes. A human runs `tasqx api token.remove` instead.",
    ),
    (
        "tokens.recompute",
        "a maintenance pass over the whole store's attribution. It is an operator action with          a runtime proportional to history, not a step in anybody's task.",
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
