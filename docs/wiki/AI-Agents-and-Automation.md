# AI Agents and Automation

tasqx treats an AI agent as a normal user. There's one JSON API underneath
everything; the CLI is one client of it, and the built-in MCP server is
another. An agent gets the same data, the same rules and the same safety
properties you do.

## tasqx setup

Connects tasqx to Claude Code, Codex CLI and Gemini CLI in one step. For each
tool it finds, it registers the MCP server (user level, write access) and
installs the `tasqx-workflow` and `retro` skills. A tool appears
only when `claude`, `codex` or `gemini` is on your PATH; with none of them, setup
says how to install one.

```console
tasqx setup
```

It's a checklist screen — Space toggles an item, Enter installs what's
ticked, q quits. Run it again later and it shows what's already in place.
Without a terminal it prints that list and exits.

- `tasqx setup --list`: what is installed, per item
- `tasqx setup --yes`: install everything not yet present, no screen
- `tasqx setup --only retro`: limit to one item (`mcp`, `tasqx-workflow`, `retro`); repeatable. Codex and Gemini items carry the tool's name: `codex:mcp`, `gemini:tasqx-workflow`. `retro` is for Claude Code only
- `tasqx setup --yes --force`: also overwrite a skill file that differs from the one tasqx carries

Each tool is registered through its own command (`claude mcp add`,
`codex mcp add`, `gemini mcp add`); tasqx never edits their config files. The
skills land in `~/.claude/skills`, `~/.codex/skills` and `~/.gemini/skills`.

The skill text is compiled into tasqx, so an upgrade brings new skill text
with it. A skill file you edited is kept unless you pass `--force` or tick it
on the screen.

## tasqx mcp

The built-in [MCP](https://modelcontextprotocol.io) server — the standard way
AI tools like Claude Code connect to external systems.

- `tasqx mcp serve`: read-only by default
- `tasqx mcp serve --scope write`: explicit write access
- `tasqx mcp instructions`: the `instructions` string `initialize` would send
  from this directory, then a counts line (rulings shown, with gist, omitted,
  bytes against the 2,800-byte cap); `--json` gives the same as fields. Take
  `--scope write` to see the write-scoped text. It reads through a running
  daemon like any other read.
- `tasqx mcp selftest`: check that your AI client will accept the server; see
  [below](#checking-your-client)

```console
tasqx mcp serve
tasqx mcp serve --scope write
```

To wire it into Claude Code by hand, without the skills that
[`tasqx setup`](#tasqx-setup) adds:

```console
claude mcp add --scope user tasqx -- tasqx mcp serve --scope write
```

By hand for the other two, the commands `tasqx setup` runs:

```console
codex mcp add tasqx -- tasqx mcp serve --scope write
gemini mcp add --scope user tasqx tasqx -- mcp serve --scope write
```

Any other MCP client takes the same shape in its config:

```json
{
  "mcpServers": {
    "tasqx": { "command": "tasqx", "args": ["mcp", "serve", "--scope", "write"] }
  }
}
```

What the agent can do: list and read tasks, add and modify them, complete
them (and learn what that unblocked), start and stop timers, tag, annotate,
wire up dependencies, create projects, and search and store
[memory](Memory.md).

`mcp serve` works on the store itself, not through a running daemon, so it
ignores `$TASQX_SOCK` (and says so on stderr). That does not hide an agent's
writes from `tasqx watch` or the desktop app: a running daemon notices changes
made by other processes on its store, so they show up live, within about half
a second.

Sixteen tools, grouped by what they do to the store: a tool that only reads
never shares a name with one that writes, and every permanent delete sits in
one tool, so a host's per-tool permission prompt means what it says. Six reads:
`next`, `list_tasks`, `get_task`, `search_memory`, `report`, `browse`.
Ten writes: `add_task`, `start_task`, `complete_task`, `modify_task`,
`annotate_task`, `work`, `memory`, `note`, `project`, `remove`
(all prefixed `tasqx_`).

A tool with more than one action takes an `action` argument; `remove` takes
`object` instead. `get_task` with `brief: true` is the pre-work brief.
`report` is `summary` and `outcomes`; `browse` is `list_memory`, `get_memory`,
`list_notes`, `get_note` and `list_projects`. `modify_task` holds `set`,
`cancel`, `reopen`, the triage verdicts, `tag`, the checks and `depend`;
`work` holds the timer's `stop`, claims, tracked-time corrections and late
token counts. `remove` is the only tool that deletes.

The forty-three one-verb tools of earlier releases still answer under their old
names, so a script that still calls the old `add_check` keeps working. The
changelog lists the few answers that changed, such as a page now cut to the
response budget.
They are not listed unless `tasqx mcp serve --legacy-tools` asks for them, and
then each description names the tool and action that replaces it.
`tasqx mcp serve --tools core` lists only the ten tools a work session uses
(`next`, `list_tasks`, `get_task`, `search_memory`, `browse`, `add_task`,
`start_task`, `complete_task`, `annotate_task`, `memory`), for a client that
pays for every listed byte; the other six stay callable. With `--legacy-tools`
as well, the old names are listed too, and the listing is no longer small.

A listed property sent as `null` counts as not sent. So clear a project of
`memory` `update` with `"project": ""`, and clear a field of `modify_task` by
naming it in `clear` (`"clear": ["due"]`). A `null` for a single field in `set`
clears it too, but when `set` names every field the nulls are read as unused,
and `nulls_hint` in the answer lists the fields that kept their value.

The tool schemas are not OpenAI strict schemas. A host that wants strict mode
has to convert them itself: closed objects, every key required, and the optional
ones nullable. tasqx accepts the null-filled calls that result.

### Checking your client

```console
tasqx mcp selftest
tasqx mcp selftest --client codex
```

This is a smoke test. It starts the server the way a client does, on a temporary
store, and works one task through it: add, next, brief, start, annotate,
complete. It then compares the tool list with what is known about Claude Code,
Codex, Gemini CLI and Cursor. `--client` names one of them (`claude`, `codex`,
`gemini`, `cursor`) and can be repeated.

It checks which schema keywords the tools use; the values of keywords are not
validated. It uses no network, starts no AI client, and does not read or write
your store, config or daemon. So a `pass` means nothing known stands in the way.
It does not show that the client on your machine is set up.

| Column | Says |
| --- | --- |
| `RESULT` | `pass`, `fail`, or `unknown` when some rule has no source or the client was never tested |
| `SCHEMAS` | whether anything known makes the client reject a tool: `accepted`, `rejected` or `unknown` |
| `LOOP` | whether the task was finished over MCP |
| `INSTRUCTIONS` | whether the server's instructions are `expected` to reach the model; `cut` or `missing` when what the loop needs is lost; otherwise `unknown` |
| `TESTED` | the day of the last test with the real client |

Below the table, each client has the size of the tool list it was sent, in bytes
and estimated tokens (bytes divided by four), the condition its instructions
depend on, such as a character limit or a trusted folder, and the version that was
tested. A narrow terminal drops columns from the right. `--json` gives
everything, with the source and date of each rule.

The exit code is 0 for `pass` and `unknown`, 1 when a client fails, and 130
after Ctrl+C, which also removes the temporary store. Closing the window or
killing the process can leave a `tasqx-selftest-*` directory in the temp folder.

Every list pages the same way: pass `limit` and `offset`, and read on from
`next_offset` until it is null.

`remove` names an annotation or a check by its id, never by its
position, so retrying a removal never removes a second one.

What makes this more than remote CRUD:

- **One call before starting, instead of five.** `get_task` with `brief: true`
  returns the task,
  each prerequisite with **what that task concluded**, what this one blocks, and
  relevant memory — under a query tasqx derives from the task's own title, tags
  and project. The agent supplies no search terms, which matters because a
  guessed term that finds nothing looks exactly like a store with nothing in it.
- **"What now" and "where was I" in one call.** `next` is `tasqx next` over
  MCP: the most urgent unblocked task, scoped by `project` and `filter`, with
  the first paragraph of its opening note. With `resume: true` it also lists
  the active tasks (and who holds each clock) and the five open tasks
  annotated most recently, each with the start of its newest note and when it
  was written. Like `get_task`, it answers the rendered view, and
  `include_json: true` adds the machine block.
- **A task with its criteria and prerequisites, in one call.** `add_task`
  takes `checks` (strings) and `depends_on` (short ids or UUIDs) and creates
  them with the task, all or nothing: an unknown prerequisite or a blank check
  refuses the whole add and creates nothing.
- **Completing a task returns what it unblocked**, so an agent can decompose a
  feature into a dependency chain with `modify_task` `depend` and then walk it,
  picking up each task the moment its prerequisites clear.
- **"Done" can mean something.** Acceptance criteria are rows with a state and a
  citation (`modify_task` `add_check` and `set_check`), not prose in an annotation that nothing
  can ask about. tasqx never *runs* a check — the criterion is a claim and the
  evidence is text it stores verbatim. Completing with one still open is not
  refused; it is counted.
- **The agent can read its own record.** `report` `outcomes` is on the read scope, so
  even a read-only session can ask what its rework rate on this project is
  before deciding how carefully to work.
- **Agents get long-term memory.** `search_memory` gives even a read-only
  agent retrieval by meaning and by words over your imported docs *and* every task
  annotation — feed it your ADRs with `tasqx memory import docs/`, and past
  decisions surface while it works. Annotations feed the same index, so an
  agent that documents its work is building the knowledge base as a side
  effect.
- **Token spend lands on the task.** `complete_task` takes token counts plus
  who spent them — or `total_tokens`, one unsplit number, when that is all
  the harness reports — and `work` `add_tokens` records a count that arrives after
  completion; a log-parse fallback fills gaps and refuses contested samples
  rather than guess. The table, the dashboard and the HTML report all show
  what each task cost.

Safety properties worth knowing:

- **Read-only sessions can't see the write tools at all** — an agent can't
  call what it isn't offered. (Scope configures the local process; it's not
  authentication.)
- **There's no bulk-delete tool, on purpose.** Cancelling goes through the
  same reversible, logged path as everything else, so an agent can't quietly
  destroy a week of work.
- The permanent deletes all live in `remove`, which says so in its
  description and carries `destructiveHint`, so the host's confirmation gate
  applies to it and to nothing that only adds.
- **`initialize` answers with `instructions`,** a scope-aware workflow the
  host may inject into the agent's system prompt; under read-only scope it
  names no write tool. It also carries the session's standing memory docs,
  for the project named by the git checkout `mcp serve` runs in, else the
  default project. Launched outside any checkout (a host that starts its
  servers in `/` or your home folder), the server asks a client that offers
  MCP roots for them once the session is initialized, and the first root
  names the project from then on: the `session` prompt and the
  `tasqx_list_tasks` `@working` rulings follow it. The whole string stays within 2,800
  bytes, because a client cuts what it is sent: the rulings come first, titles
  before any gist, and when some do not fit the string says how many and the
  `tasqx_browse` `list_memory` call that lists them.
- **The same string is the `session` prompt** (`prompts/list`,
  `prompts/get`), for a host that never shows `instructions` to the agent.
  It is packed again on each call, so a ruling stored mid-session is in it,
  and it is what `tasqx mcp instructions` prints. The one difference is the
  doc-freshness line, which only the prompt carries, and which the CLI only
  dry-runs. In Claude Code it is `/mcp__tasqx__session`.
- **A write-scoped session also refreshes imported docs from disk** at its
  first tool or prompt call, so it works on the working tree with no
  watcher and no daemon job needed, and the handshake writes nothing and
  never waits on another writer. While another process holds the store's
  write lock the refresh is skipped after a quarter second and tried again
  at the next call. A read-only session skips the sweep. The
  `session` prompt names how many docs were refreshed or went missing only
  when that count is not zero.

`tasqx_get_task`, briefed or not, takes a `view` argument, `"markdown"`
by default. Pass `view: "card"` when a person has to decide on the task — one
the agent proposes adding, or one they asked about: the rendered block becomes
a fixed-width, box-drawn card meant to be pasted whole into a chat reply or a
document, instead of the usual prose. The same card is available from a
shell: `tasqx show 42 --card` prints the identical bytes.

Routine events do not need a card. Starting or completing a task is one line
the agent writes from what it already read — the brief and the completion's
`unblocked` list:

```text
▶ #711 Add unc output style · M · 20m · 0/2 checks
✔ #711 done · 2/2 checks · unblocked #712
```

A subagent handed a task runs `tasqx show <id> --card` itself instead of
receiving the card pasted into its brief.

It answers the rendered view and nothing else. The machine-readable
JSON block is the same result a second time, so it is sent only when you ask
for it with `include_json: true` — worth doing when a script parses the
answer, and a waste of the response budget when an agent is going to read it.

A few more places the response is shaped for the reader that is actually
paying for it:

- **`tasqx_list_tasks`** answers a compact row by default — `short_id`,
  `title`, `status`, `priority`, `urgency`, `blocked`, `due`, `project`,
  `tags` — with any null key omitted; an explicit `fields` list, `[]`
  included, returns the engine's own full row.
- **`tasqx_complete_task`** refuses a task with open blockers and names them;
  `force: true` completes it anyway, and the override is recorded and counted
  in `tasqx_report` `outcomes`. Pass `view: "card"` when a person has to decide on
  the outcome: the answer then leads with the box card of the task as
  completed, so no `tasqx_get_task` re-read is needed. A routine completion
  leaves it out and prints the one `✔` line above.
- A long annotation body is cut in a `tasqx_get_task`
  response with a marker naming its real size; `max_body_bytes` raises the
  cap, and a removed annotation is listed as a tombstone rather than
  disappearing from the count.
- A brief (`tasqx_get_task` with `brief: true`) holds half its memory page for knowledge docs (from
  `memory add` / `memory import`), so a ruling is not buried under a
  project's own, more numerous, task annotations.
- A brief pages the task's annotations the way a plain `tasqx_get_task`
  does: the newest 20 by default, `annotations_limit` and
  `annotations_offset` to choose another page. A brief over the response
  budget drops memory hits first, then older annotations, and the view names
  the `annotations_offset` that reads the rest.

### Why the tool descriptions are short

Every tool description states its contract — what the call does, what it
returns, and the one rule you need to call it right — and cites a `D`-number
when a design decision is behind that rule. The reasoning is in `DESIGN.md`
§12 under that number, and `tasqx_search_memory` finds it once the repository's
docs have been imported with `tasqx memory import`. The descriptions are short
because most clients inject the whole roster into every request, a few
thousand tokens on every prompt.

A few facts the short descriptions no longer spell out, that you may still
want to act on:

- **`annotations_limit` and `include_json` spend the same budget.** A
  `tasqx_get_task` response is fitted to a byte budget, and the machine-readable
  JSON block is charged first. A big annotation page together with
  `include_json: true` therefore buys less history than the page you asked for.
- **A report with too many groups names the ones it leaves out.**
  `tasqx_report` keeps the groups that fit the byte budget, lists the rest in
  `omitted_groups`, and `groups_hint` says how to read them: name them in
  `filter`, or ask for fewer `metrics`. `tasqx report` prints every group.
- **`budget_tokens` stops nothing.** tasqx is called between turns and cannot
  interrupt one. It counts fresh tokens only — input, output and cache
  creation, never cache reads — so a task that blows its budget is a signal it
  was too large to hand over whole, not an error.
- **`tasqx_start_task` takes `actor` and `keep`.** Each MCP connection gets
  its own actor id, and starting a task while a *different* actor holds a
  running clock is refused rather than silently stopping their timer. Pass
  `keep: true` to run both deliberately — which is what several agents working
  in parallel need.
- **A claim is how parallel agents stay off each other's work.**
  `tasqx_start_task` with `claim: true` takes one before it starts, and
  `tasqx_work` `claim` takes or renews one on its own. A claim is a lease, 30 minutes unless `lease` names another length and at most
  24 hours, held by the connection (or the `actor` you name). While it is live
  the task leaves every other connection's `@working` and `tasqx_next`, their
  `tasqx_work` `stop`, `tasqx_complete_task` and `tasqx_modify_task` `cancel` on it need
  `force_claim`, and
  their `tasqx_start_task` on it is refused naming the holder and the expiry.
  Claim again to renew; `tasqx_work` `release`, completing or cancelling gives it
  up; an expired lease is anyone's. Claim before you start when more than one
  agent works the same store. The connection id changes when the server
  restarts, so an agent that may reconnect should pass its own stable `actor`
  (its session id) to claim, start, complete, cancel and release; a claim
  stranded by a dead session is freed by `force_claim: true` on
  `tasqx_work` `release` or by its lease running out.
- **`tasqx_remove` `annotation` redacts the event too.** It overwrites the body
  in the annotation row *and* in the original write's audit event, in one
  transaction, so a secret pasted into a note is also gone from an export.
  `tasqx undo` cannot bring it back.
- **`tasqx_annotate_task` `update` corrects a note in place.** The id, timestamp and
  position stay, so a corrected first note is still the card's Description,
  and memory search stops finding the old sentence. `tasqx undo` puts the
  previous text back.
- **`tasqx_annotate_task` `move` moves a note to another task.** For a note written
  on the wrong task: the id, text and timestamp are kept, search follows, and
  `tasqx undo` puts it back. `update` and `tasqx_remove` `annotation` take the note's full id, a unique prefix of eight or
  more characters, or its 1-based position on the task.
- **Proposals can wait in triage.** `tasqx_add_task` with `status: "triage"`
  files a task outside `@working`, `next` and the urgency ranking, so work an
  agent discovers mid-task does not compete with the planned backlog;
  `discovered_from` links it to the task it was found on. Set
  `tasqx config set mcp.add_status triage` and every MCP add that names no
  status lands there. `tasqx_modify_task` `accept`, `decline` or `duplicate` (or `tasqx accept`, `decline`,
  `duplicate` at a shell) settles each one; `tasqx triage` lists the inbox
  with the tool that filed each proposal.

The server's `instructions` block is the short version of how to work, so a
fresh install already nudges the agent to search before deciding and to write
as it works. The skill in
[`.claude/skills/tasqx-workflow/`](../../.claude/skills/tasqx-workflow/SKILL.md)
— `tasqx setup` installs it for you, or Claude Code picks it up automatically
inside the tasqx repository — is the fuller version.

For the full workflow — what deserves a backlog entry, searching memory before
starting, annotating before completing — see the
[AI agent guide](../guides/ai-agent-workflow.md) and the
[agent starter prompt](../guides/agent-starter-prompt.md). For the session-end
retrospective that has the agent record what each task taught, see
[A self-improving agent](../guides/self-improving-agent.md).

## tasqx work

Starts your agent on a task in one command. tasqx runs the official `claude`
or `codex` binary on your PATH, on this terminal, and waits for it. It holds no
AI and no credentials of its own: the agent is logged in your way.

```console
tasqx work 12 --agent claude
```

Before the agent starts, tasqx claims the task for 24 hours and starts its
timer. The agent gets the task's brief, its acceptance checks and your
standing rulings as start context: the rulings for this directory's project,
ranked for the task, with the ones it pins first. When the task has no
checks yet, the agent is told to ask you what "done" means and to record it
with `tasqx_modify_task` `add_check` before it starts. When the agent exits, the timer stops
and the claim is released. The agent's exit code is the command's.

Every argument is optional:

- `tasqx work` without a ref opens the [`pick`](Getting-Started.md) browser on
  what `tasqx next` would answer, under the heading `CHOOSE A TASK TO LAUNCH`.
  Enter launches the marked task; while you type a search, Enter only ends the
  typing, and it takes a second press to launch: holding the key down does not. Tasks someone has claimed and tasks that are already running are left
  out.
- Without `--agent`, tasqx uses the agent you chose last time. If only one is
  installed, it uses that one. Otherwise it asks once, with the default under
  Enter, and remembers the answer. `tasqx config set work.agent codex` changes
  the remembered agent.

Leaving the browser or the question changes nothing. In a script or a pipe
nothing is asked: a missing ref or agent exits 2 and names the flag to pass.

The agent also gets `TASQX_WORK_TASK`, `TASQX_WORK_SESSION` and
`TASQX_WORK_CONTEXT` in its environment (Codex also gets
`TASQX_WORK_SESSIONS`, see [tasqx hook](#tasqx-hook)), and the store `tasqx work` used
(`TASQX_DB`, plus `TASQX_SOCK` through a daemon), so the agent's own tasqx
calls reach the same store. The agent owns the terminal, so `--json` does not
apply to `tasqx work`. Claude Code gets the context through
`--append-system-prompt-file` and Codex through `-c developer_instructions`.
tasqx never edits `~/.claude` or `~/.codex`.

## tasqx hook

`tasqx work` also registers one hook command for the session, on the
`SessionStart` and `SessionEnd` events: `tasqx hook claude` for Claude Code,
through `--settings`, and `tasqx hook codex` for Codex, through `-c hooks.*`.
You do not run it yourself. The command is always the same; it reads the event
from the JSON the agent writes on its stdin. It acts only inside the
`tasqx work` session it was registered for, and it never breaks the agent:
anything it cannot do is one line on stderr, and it exits 0.

The session's tokens are measured from its transcript when the task
completes, by a running daemon with `tokens.enabled` on (it is off by default;
see [token accounting](../guides/token-accounting.md)). A task that is never
completed shows no tokens for its work sessions; one completed without that
setup is measured once such a daemon runs, while the transcript is still on
disk. Codex picks its own session id, and `tasqx hook codex` tells it to
`tasqx work`, which records it on the task when codex exits. When the agent
runs `tasqx done` on its task before then, that `done` names codex and the
session itself: the id the hook gave, or without the hook the one rollout codex
started in the launch directory. When that session is not known (after a
`/new` inside codex, or with no single matching rollout), the `done` names
nothing, and that session goes unmeasured rather than another one counted. When an earlier session (a Claude one, say) also worked
on the task since its last completion, the `done` names nothing, so the earlier
session is measured, and the codex session that finished the task is not.

Codex runs a hook only after you trust it, and skips an untrusted one without
a word. Trust it once: start `codex`, run `/hooks`, and trust
`tasqx hook codex`. Until you do, `tasqx work` finds the session from the
rollout codex wrote in this directory, and tells you once how to trust the
hook (`work.codex_hook_hint` remembers that it did). When two codex sessions
started in this directory while it ran, tasqx cannot tell which was its own,
says so, and records neither.

## tasqx api

The JSON API without a server: one request envelope in on stdin, one response
out on stdout.

```console
echo '{"tasqx":"1","method":"task.list","params":{"filter":"@working"}}' | tasqx api
```

Method and params go in; a result or an error comes out. Every method the
engine has is callable this way — `tasqx docs` carries the full method table. Exit codes mirror the error model: `0` ok, `2` bad request,
`4` not found, `5` conflict, `6` unsupported API version — plus `1` for
`internal`, or for a failure beneath the request such as a store that would
not open.

`token.add` self-reports a turn's token counts against a task — the primary
source the TOKENS column reads ([`tasqx tokens`](#tasqx-tokens)). And
[`tasqx export` / `tasqx import`](Import-and-Export.md) round-trip the store as
canonical JSON.

## tasqx daemon

A long-lived server on a local socket (or named pipe on Windows). You don't
need it for everyday use — every command works standalone — but it adds three
things:

```console
tasqx daemon
```

1. **One writer, many clients.** While it runs, ordinary commands
   automatically route through it, so several agents and terminals can hammer
   the same store without stepping on each other.
2. **Live pushes.** Every change is announced to subscribers — that's what
   [`tasqx watch`](Dashboard-and-Live-View.md#tasqx-watch) listens to.
3. **Reminders fire.** The daemon is the process that watches the clock; see
   [Dates, Reminders and Recurrence](Dates-Reminders-and-Recurrence.md#reminders).

Ctrl-C stops it cleanly. `--no-daemon` on any command skips the routing when
you need a command to run strictly in-process.

`$TASQX_DB` always wins over a daemon on another store. If it names the file
the daemon serves, commands route through the daemon as usual. If it names a
different file, a daemon found on the default socket is passed over and the
command runs in-process against `$TASQX_DB`. A daemon you named yourself, with
`--socket` or `$TASQX_SOCK`, that serves a different file is a contradiction:
the command is refused with exit 2, naming both files.

`otlp.enabled = true` (in `config.toml`) starts a local OTLP/HTTP receiver in
the daemon on 127.0.0.1 (`otlp.port`, default 4318), capturing an AI tool's own
token telemetry live instead of parsing its transcript after the fact. For
Claude Code:

```console
export CLAUDE_CODE_ENABLE_TELEMETRY=1
export OTEL_LOGS_EXPORTER=otlp
export OTEL_EXPORTER_OTLP_PROTOCOL=http/json
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318
```

Gemini CLI takes the same two `OTEL_EXPORTER_OTLP_*` variables, and Codex the
`[otel]` table in `~/.codex/config.toml`. The receiver is independent of
`tokens.enabled`: self-reported counts (`task.done`, `token.add`) work with
both settings off. The
[token accounting guide](../guides/token-accounting.md#the-otlp-receiver) has
the rest.

## tasqx tokens

Maintenance for token accounting — the feature that answers "what did agent
work on this backlog actually cost?"

Agents self-report token counts when completing a task (that's the primary
channel — only the agent knows which task a conversation served). A
log-parsing fallback fills gaps by reading session transcripts, and it
*refuses* to guess: a sample claimed by two tasks' time windows is dropped
rather than attributed to the wrong one.

| Command | What it does |
|---|---|
| `tasqx tokens add 602 --total 37898` | Record a count that arrived after completion, as one unsplit number |
| `tasqx tokens add 602 --in 18400 --out 2600` | The same, split into buckets |
| `tasqx tokens recompute` | Dry run: shows what would change, writes nothing |
| `tasqx tokens recompute --apply` | Actually rewrite the log-parse attributions |

Stop any running daemon before `--apply` — this one runs strictly in-process.

Where the numbers surface: the task table's TOKENS column, the dashboard's
TOKENS panel, and the HTML report's header tiles — always as separate buckets
(input, output, cache read, cache creation), never a misleading blended total.
A count reported as one number stays one number, shown as `total (unsplit)`.
What each confidence grade means, and why a self-report is `medium`, is in the
[token accounting guide](../guides/token-accounting.md#how-much-to-trust-a-figure).

### Token accounting

When an agent (or script) drives the CLI instead of MCP, the same reporting
travels as flags on `start` and `done`:

```console
tasqx start 42 --client 'claude-code 2.1' --session-id $SID
tasqx done 42 --client 'claude-code 2.1' --session-id $SID
```

`--client` selects the transcript parser; without these flags no transcript is
ever read and the task simply reports zero tokens.

## One rule for anything automated

A bare `tasqx` on what looks like an interactive terminal opens the
full-screen [dashboard](Dashboard-and-Live-View.md#tasqx-dashboard) and waits
for a key. Harnesses that allocate a pty look interactive. So in scripts and
agent tooling, always spell the verb: `tasqx list`, never bare `tasqx`.
