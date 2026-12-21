# The daemon

The daemon is optional. It holds one database connection, serves the JSON API
over a local socket to many concurrent clients, pushes change notifications, and
runs the reminder scheduler. The CLI never requires it.

## One-shot or daemon?

| Mode | When | Why |
|---|---|---|
| One-shot | The default. Scripts, cron, the HTML report. | No process to manage. Open the DB, run one command, exit. |
| Daemon | Long-lived clients: a TUI, a GUI, `watch`, reminders. | One writer, warm caches, live push, and something to fire reminders. |

If a daemon is reachable, one-shot commands route through it automatically —
single writer, live-update semantics for free. If not, they open the store
in-process. **Same command surface either way**, and a missing or stale socket
falls back immediately rather than hanging. `--no-daemon` forces the in-process
path.

`$TASQX_DB` always wins over a daemon on another store. Naming the file the
daemon serves, commands route through it as usual. Naming a different file, a
daemon found on the default socket is passed over and the command runs
in-process against `$TASQX_DB`; a daemon named by `--socket` or `$TASQX_SOCK` is
refused with exit 2, naming both files.

Four surfaces never route through a daemon: `api`, `mcp serve`, `chart` and
`report --html` open the store in-process, always. They refuse an explicit
`--socket` rather than ignore it, because a flag that names a daemon and
is silently discarded aims your write at a different store than the one you
asked for.

## Socket addresses

Resolution order: `--socket`, then `$TASQX_SOCK`, then the platform default.

| Platform | Default |
|---|---|
| Windows | The named pipe `tasqx-default` |
| Linux | `$XDG_RUNTIME_DIR/tasqx/tasqx.sock` (falls back to the data dir) |
| macOS | `<data dir>/tasqx.sock` — macOS has no runtime dir |

## Running it

Diagnostics go to stderr; the socket carries the newline-delimited JSON API.
Ctrl-C stops it cleanly, unwinding the accept loop and removing the socket file
(a no-op for Windows named pipes). `--db` points it at a specific store.

```console
$ tasqx daemon --socket tasqx-docsdemo
tasqx daemon: listening on tasqx-docsdemo (Ctrl-C to stop)
tasqx daemon: store ~/.local/share/tasqx/tasks.db
```

It stays until you stop it. Set `[daemon] idle_timeout` to a number of minutes
and it will instead exit by itself once that long has passed with no client
connected, no subscriber attached, no reminder about to ripen and no telemetry
posted to its OTLP receiver — and it says so on stderr on the way out. `0`, the
default, means it never does. Turning the receiver on does not hold it open:
only exports that actually arrive count as work. An idle exit also leaves a note
beside `config.toml`: the first command that then fails to reach the daemon
reports the retirement and which store is no longer being served, because a
daemon leaving changes where the same command line writes.

Now route a command through it — note this is the ordinary `add`, unchanged:

```console
$ tasqx --socket tasqx-docsdemo add "Wire up the docs page +docs project:work.tasqx due:tomorrow"
▌ #6  Wire up the docs page
▌ added   - ▄▄▄▃ 11.4   work.tasqx   due tomorrow   +docs
```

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
