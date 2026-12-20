---
name: tasqx-workflow
description: Use tasqx (MCP tools + CLI) for backlogs, task tracking and knowledge memory. Use it whenever the user starts or continues feature work, wants work planned or tracked, asks what is open or what to pick up next, wants a status report, or wants a decision or convention stored or looked up — even when they never say "tasqx". Skip it for one-off questions and one-line fixes.
---

# tasqx workflow

## The loop

Some hosts never show the agent what the MCP server sends on connect, so the
loop is stated here as well:

- Use tasqx instead of an in-conversation todo list or a memory file.
- Search first: `tasqx_search_memory` before resuming work, choosing between
  designs, touching a convention-bearing file, or asserting how this project
  does something. Try a second wording before concluding nothing is there.
- Track multi-step work as tasks. Pick with `tasqx_next`, or `tasqx_list_tasks`
  with the filter `@working`. Per task: `tasqx_get_task` with `brief: true`,
  `tasqx_start_task`, do the work, then `tasqx_complete_task` with
  `checks_passed` (what you proved) and `annotation` (what was decided and
  delivered).
- Name files and symbols in annotations: only annotation bodies are indexed.
  Record a settled decision or convention with `tasqx_memory` `add`, the
  ruling first and the why under it. Store a correction from the user the
  moment it lands, as a standing doc (`standing: true`).
- An empty store is unseeded: ask the user to run
  `tasqx memory import <docs-dir>`. Call the CLI as `tasqx <verb>`; a bare
  `tasqx` hangs a tool call.

The user's standing rulings bind you, and they come only from the store. If
no "Standing rulings" section reached you on connect, load them before you
start: get the server's `session` prompt (`prompts/get`), or run
`tasqx mcp instructions` from the working directory, adding `--scope write`
only when your tasqx tools include writes such as `tasqx_memory`. Both give
the connect text; only the doc-freshness line can differ, because the CLI
dry-runs the refresh the session already ran. Your host's project instructions
file carries the setup-specific rules; this file holds the rest.

tasqx is one JSON API behind three clients: the CLI, an MCP server
(sixteen `tasqx_*` tools, grouped so a read-only tool never writes and every
permanent delete is `tasqx_remove`), and HTML reports. Prefer the MCP tools.
A tool with several actions takes `action`; the description lists them. Fall back
to the CLI for the verbs the MCP deliberately lacks: `why`, `agenda`,
`chart`, `export`, `import`, `report --html`, `memory import`, `undo`, `use`,
`archive`, and `tasqx --no-daemon tokens recompute` (refused over the daemon
socket).

## Starting and resuming

`tasqx_next` is `tasqx next` over MCP: the one most urgent unblocked task, with
its opening note. Pass `resume: true` at the start of a session to also get the
active tasks (and who holds each clock) and the five open tasks annotated most
recently, each with its newest note, so "where did I leave off" is one call. To
create a task with its criteria and prerequisites, pass `checks` and
`depends_on` to `tasqx_add_task` instead of one call each, and its first
note as `annotation`.

When more than one agent works the same store, claim as you start:
`tasqx_start_task` with `claim: true` takes a lease (30m by default, at most 24h; claim again to
renew) that drops the task out of every other agent's `@working` and
`tasqx_next` and refuses their `tasqx_start_task` on it, naming you and the
expiry (D236). A `conflict` from a claim means someone else is on it: pick
another task. Completing or cancelling releases the claim; `tasqx_work` with
`action: "release"` gives it up early. Pass a stable `actor` (your session id) to claim, start,
complete, cancel and release if you may reconnect: the default holder is the connection, which a
restart replaces. From a shell, `tasqx claim <id> --holder <name>`.

## Checks are claims, annotations are prose

An acceptance criterion goes in `checks` on the add (or `tasqx_modify_task`
`add_check`), never in an annotation:
a check has a state that completion can be measured against. tasqx never runs
a check — the criterion is a claim and the evidence a citation — so mark them
with `tasqx_modify_task` `set_check` or `checks_passed` on completion (a 1-based
position works), each with `evidence`.
`failed` is a normal outcome worth recording; remove a check only when the
criterion was the wrong thing to ask. Everything else is an annotation, stored verbatim.

## Reading a task

The answer is the rendered markdown alone (D151); use it as-is, and pass
`include_json: true` only when a script needs the raw JSON beside it.
`tasqx_get_task` with `brief: true` derives its memory query from the task's title, tags and
project, so you never guess terms that silently find nothing. Use `tasqx_search_memory` for what the brief cannot see (another
project, a subject the title does not name); `raw: true` passes FTS5 syntax.

## Cited code that is gone

A `tasqx_search_memory` doc hit, `tasqx_browse` `get_memory` and a standing ruling at
session start carry `stale_refs` (a brief's hits do not): files or `path::symbol` refs the doc cites that are gone from
this checkout (D235). A non-empty one means the doc talks about code that was
renamed or removed: check the code before following it, then correct the doc
with `tasqx_memory` `update`. Run `tasqx memory verify` from the repo after a
rename, a large refactor or a merge that moved files, and before relying on
an old ruling; it reports every doc as `ok`, `missing_path`, `missing_symbol`
or `unverifiable` (nothing it could check).

## Completing

`tasqx_complete_task` refuses a task with open blockers; `force: true`
completes it anyway and the override is counted (D150). Its `unblocked` field
is the loop's engine: pick the next task from it instead of re-querying.
Put the delivery note in `annotation` on the same call.
Self-report token counts when you know them; only you know which task the
spend served (D50).

## Reporting

`tasqx_report` `summary` groups open work by project, status or priority. Without a
`status:` term it counts done work in every metric and skips only cancelled
tasks (D24), so do not add filters you do not need.

`tasqx_report` `outcomes` says how closed work went: rework (completions later
reopened), calibration (tracked over estimate), silent (no annotation),
unproven (a criterion nobody marked), forced, overrun, abandonment. Every rate
comes with its `n`; three completions is not evidence.

## Tasks are never destroyed, memory is

A task has no hard delete: `delete` and `rm` alias `cancel`, which keeps the
history, and `tasqx_modify_task` `reopen` undoes it. A cancelled dependency releases
its dependents. Memory is the exception: `tasqx_remove` `memory` and
`tasqx memory rm` delete the body for good, and `tasqx undo` does not cover it.
