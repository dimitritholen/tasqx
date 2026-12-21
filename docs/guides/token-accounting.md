# Counting AI token spend per task

tasqx attributes AI token usage to the task the spend served — always as four
separate buckets (input, output, cache read, cache write), never a blended
total: cache-read tokens cost a fraction of fresh ones, so one number would
destroy exactly the split a cost report needs. The terminal report's TOKENS
column names the largest bucket and its own count (`cacheR 13.6M`);
`tasqx report --json` and the HTML report carry all four.

## Turn it on

```console
tasqx config set tokens.enabled true
```

That switch lets the daemon parse tool transcripts after a completion — nothing
is measured through it without a running daemon (`tasqx daemon`). Self-reports
on completion need no daemon and no switch.

## Three channels

**Self-report** — the primary channel. An agent completing a task over the API
or MCP passes what it spent: `input_tokens`, `output_tokens`,
`cache_read_tokens`, `cache_creation_tokens` (any one count is enough) plus an
optional `tool` and `model`. The agent is the only party that knows which task
the spend served; completing without counts earns a `tokens_hint` saying so.

A harness that reports only one number passes `total_tokens` instead of the
four, never beside them. It is stored as its own kind, shown as
`total (unsplit)`, and never split into input and output. A count that
arrives after the task was completed goes through `tasqx_work` `add_tokens` over MCP,
or from a shell:

```console
tasqx tokens add 602 --total 37898
tasqx tokens add 602 --in 18400 --out 2600 --tool claude-code
```

**Log-parse** — the fallback. Name the calling tool on `start`/`done` and the
daemon reads the tool's own transcript afterwards:

```console
tasqx done 4 --client "claude-code 2.1" --session-id "$SID" --transcript-path "$TP"
```

Parsers exist for Claude Code, Codex, Gemini CLI and GitHub Copilot CLI, picked
from `--client` by substring — without it no transcript is ever read.

A plain `tasqx done` can be measured too, from the sessions the task's starts
named, as `tasqx work` records them: each distinct session since the task's
previous completion is considered once. That needs the recorded session id to
match the agent's own transcript. Claude Code sessions launched by `tasqx work`
match. Codex picks its own session id, so `tasqx work` records it when Codex
exits: the id its `tasqx hook codex` hook reported, or, while that hook is not
trusted, the one rollout Codex started in the launch directory. When two Codex
sessions started there during the launch, neither is recorded. A `tasqx done`
the agent runs on its own task before Codex exits names Codex and that session:
the id the hook gave, or without the hook the one rollout Codex started in the
launch directory. When that session is not known (after a `/new` inside Codex,
or with no single matching rollout), the `done` names nothing, and that Codex
session is not measured rather than another one counted. When a session from before this launch also worked on the task since
its previous completion, that `done` names nothing, so the earlier sessions are
still measured; the Codex session finished inside the launch is then not. A
reopened task completed again by the agent's MCP `tasqx_complete_task`, which
names the client alone, can count the earlier cycle's Codex usage a second time.
This is a known limit.

Given a session id, Claude Code and Codex read only the matching session's
transcript, so another session running at the same time is not counted. When a
completion names a Claude Code session that no transcript matches, the scan
falls back to the whole window. Gemini CLI and GitHub Copilot CLI cannot narrow
by session, so each one's discovery runs at most once for a task, however many
of its sessions the task had. Those logs already hold every session's spend, so
they replace that tool's telemetry for the task instead of adding to it, as long
as they hold at least as much; otherwise the telemetry stands.

**Telemetry** — the opt-in OTLP receiver below. Samples are matched to the task
by session id, and beat log-parsing when both are available, except in the
case above: for Gemini CLI and GitHub Copilot CLI on a completion without
correlation, logs that were read and hold at least as much replace the
telemetry.

## How much to trust a figure

Every measurement carries a confidence. It grades how firmly the tokens are
tied to this task, not how precise the counts are: every channel reads
per-request figures.

| Channel | Earns | When |
|---|---|---|
| Telemetry (`otel`) | `high` | Always: samples are matched to the task by session id |
| Log-parse | `high` | An explicit `--transcript-path`, with the completion's session id confirmed in the file |
| Log-parse | `medium` | An explicit path to a file with no per-session anchor (Gemini, Copilot) |
| Log-parse | `low` | No path: the transcript was found by scanning, narrowed to the transcript that matches the session id when one does (Claude Code, Codex), otherwise matched on time overlap alone |
| Log-parse | `low` | `tokens recompute` found the transcript gone, so it kept the counts and lowered the grade |
| Self-report | `medium` | Every report on `done`, `tasqx_work` `add_tokens` and `tokens add`; `token.add` through `tasqx api` also accepts `low` |

A self-report is `medium` and can never be `high`. Only the agent knows which
task the spend served, so self-report is the primary channel. But nothing
tasqx holds can check the number, and the grade describes how checkable a
figure is, not how much the reporter is trusted. A report stays unverifiable
however much you trust whoever sent it.

## The OTLP receiver

`tasqx config set otlp.enabled true` makes the daemon listen on
`127.0.0.1:4318` (`otlp.port` to change it) — loopback only, never exposed.
Point Claude Code at it with four environment variables:

```console
export CLAUDE_CODE_ENABLE_TELEMETRY=1
export OTEL_LOGS_EXPORTER=otlp
export OTEL_EXPORTER_OTLP_PROTOCOL=http/json
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318
```

The endpoint is the base URL — the exporter appends `/v1/logs` itself, which is
the path tasqx parses (`/v1/metrics` is accepted so exporters do not retry, but
never parsed). Receiver and exporter are both off by default, so no telemetry
moves until you turn on both.

## The rules

One task never mixes channels: a self-report is authoritative, and log-parsing
stands down for a task the agent already measured. A transcript sample banked
by one task is claimed globally — no other task can earn it, whatever its
re-read timestamp later says — and a sample falling inside two tasks' windows
is contested and banked for no one. Only contest ever removes tokens: a
transcript that goes missing or re-reads differently keeps its counts with
confidence downgraded to `low`, never deleted blind.

## Budgets: the other direction

Accounting tells you what a task cost once it is over. A budget is the same
number read before that:

```console
tasqx add Port the payment adapter --budget-tokens 200000
```

It counts **fresh** tokens — input, output and cache creation — and ignores
cache reads, because a budget dominated by re-reads measures how often the agent
re-read its own context rather than how big the work was. An unsplit
`total_tokens` counts in full: nothing can say how much of it was cache reads,
and counting none of it would let an unsplit report hide an overrun. That is not a blend of
the four buckets; those stay split everywhere they are reported.

**It stops nothing.** tasqx is a store an agent calls between turns: it never
sees the turn and could not interrupt one. An overrun is a signal, and usually
one signal in particular — the task was too big to hand over whole.
`tasqx report --outcomes` counts overruns so you can see which kinds of work
keep being cut too large.

## Repairing old history

| Command | What it does |
|---|---|
| `tasqx tokens recompute` | Dry-run: per-task delta, writes nothing |
| `tasqx tokens recompute --apply` | Write the repair |

The one verb in the API built to delete measurement rows, so the dry-run
default is the safety, not a convenience. It parses transcripts and runs
in-process only — a daemon refuses it over the socket; stop the daemon and run
`tasqx --no-daemon tokens recompute`.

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
[token accounting guide](#how-much-to-trust-a-figure).

### Token accounting

When an agent (or script) drives the CLI instead of MCP, the same reporting
travels as flags on `start` and `done`:

```console
tasqx start 42 --client 'claude-code 2.1' --session-id $SID
tasqx done 42 --client 'claude-code 2.1' --session-id $SID
```

`--client` selects the transcript parser; without these flags no transcript is
ever read and the task simply reports zero tokens.
