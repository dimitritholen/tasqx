# Counting AI token spend per task

See how many tokens your agent used for each task.

You find the numbers in the TOKENS column of `tasqx report`, on the
[dashboard](../wiki/Dashboard-and-Live-View.md) and in the
[HTML report](../wiki/Reports-and-Charts.md#tasqx-report).

tasqx counts four kinds: input, output, cache read and cache write. It does not add them
up, because a cache read costs much less than the others. The TOKENS column shows the
largest kind. `tasqx report --json` and the HTML report show all four.

## Three channels

There are three ways to get the numbers. The first needs no settings.

| | How it works | What you do |
|---|---|---|
| **The agent says it** | It gives the numbers when it finishes a task | Nothing |
| **tasqx reads the logs** | The daemon looks in the logs of the agent afterwards | [Turn it on](#turn-it-on) |
| **The agent sends it** | Claude Code sends its numbers to the daemon while it works | [Set it up](#the-otlp-receiver) |

If the agent gives its own numbers, tasqx uses those and does not read the logs.

## The agent says it

An agent on [MCP](../wiki/Connect-Your-Agent.md) gives the numbers in `tokens`, when it
calls `tasqx_complete_task`. In a terminal it looks like this:

```console
tasqx done 42 --tool claude-code --input-tokens 4200 --output-tokens 900
```

If only one number is known, use `--total-tokens`. The reports show it as
`total (unsplit)`.

Do you get the number later? Then [add it](#tasqx-tokens) to the finished task.

## Turn it on

To let tasqx read the logs of your agent:

```console
tasqx config set tokens.enabled true
tasqx daemon
```

The [daemon](../wiki/The-Daemon.md) must run. tasqx can read the logs of Claude Code,
Codex, Gemini CLI and GitHub Copilot CLI.

It must know which agent did the work. It knows this by itself when the agent uses MCP,
or when you start it with [`tasqx work`](../wiki/Several-Agents.md#tasqx-work). In a
script you say it yourself:

```console
tasqx start 42 --client "claude-code 2.1" --session-id "$SID"
tasqx done 42 --client "claude-code 2.1" --session-id "$SID"
```

### When it cannot tell

- **Two tasks at the same time.** If tokens can belong to two tasks, tasqx counts them
  for neither.
- **Gemini CLI and Copilot CLI** do not say which session a log belongs to. tasqx then
  looks at the time.
- **Codex** chooses its own session number. `tasqx work` finds it. If two Codex sessions
  start in the same folder at the same moment, it cannot, and counts nothing.
- **A Codex task that is reopened and finished again** can be counted twice.

## The OTLP receiver

Claude Code can send its numbers to the daemon. Turn on the receiver, and start the
daemon again:

```console
tasqx config set otlp.enabled true
```

Then set these variables before you start Claude Code:

```console
export CLAUDE_CODE_ENABLE_TELEMETRY=1
export OTEL_LOGS_EXPORTER=otlp
export OTEL_EXPORTER_OTLP_PROTOCOL=http/json
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318
```

The receiver only listens on your own computer. To use another port, change
`otlp.port`.

## How much to trust a figure

Each number has a grade. It says how sure it is that the tokens belong to this task.

| Where it comes from | Grade | When |
|---|---|---|
| Sent by the agent | `high` | Always. The session number is part of it |
| Read from a log | `high` | You named the log file, and the session number is in it |
| Read from a log | `medium` | You named the log file, but it has no session number |
| Read from a log | `low` | tasqx had to look for the log file, or the file is gone now |
| Said by the agent | `medium` | Always. tasqx cannot check it |

## Budgets: the other direction

You can say beforehand how much a task may cost:

```console
tasqx add "Port the payment adapter" --budget-tokens 200000
```

This does not stop the agent. `tasqx report --outcomes` counts the tasks that went over
it. A task that does was often too large.

The budget counts input, output and cache write. It does not count cache read.

## tasqx tokens

Adds or repairs token counts.

| Command | What it does |
|---|---|
| `tasqx tokens add 42 --total 37898` | Adds one number to a task |
| `tasqx tokens add 42 --in 18400 --out 2600` | Adds them by kind. There are also `--cache-read` and `--cache-creation` |
| `tasqx tokens add 42 --total 37898 --correct` | Replaces the number you added before |
| `tasqx tokens recompute` | Reads the logs again, and shows what would change |
| `tasqx tokens recompute --apply` | Makes those changes |

Counts add up. So when a number you added is wrong, do not add the right one beside it:
use `--correct`. It replaces every number that you added to the task yourself, so give
the total of all you spent on the task, not of the last turn. A number from the logs
stays, and so does the number of somebody else. `tasqx history 42` shows
the old and the new one, and `tasqx undo` puts the old one back.

An agent corrects its own number with the MCP tool `tasqx_work`, action `add_tokens` and
`correct: true`. To correct it for the agent, name the agent: `--holder` with the name
that `tasqx history 42` shows after `by`. Without it, `--correct` refuses and tells
you who added the numbers that are there.

`recompute` changes only the numbers that came from logs. It does not work while a
daemon runs. Stop it first, or use `tasqx --no-daemon tokens recompute` to look without
changing anything.
