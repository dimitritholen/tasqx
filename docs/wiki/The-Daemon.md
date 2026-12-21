# The daemon

The daemon is `tasqx` running all the time in the background of your work. Most
commands do not need it. Start it when you use:

- the [desktop app](Desktop-App.md)
- [`tasqx watch`](Dashboard-and-Live-View.md#tasqx-watch) or
  [`tasqx board`](Dashboard-and-Live-View.md#tasqx-board)
- [reminders](Dates-Reminders-and-Recurrence.md#reminders)
- [token measurement](../guides/token-accounting.md#turn-it-on) from agent logs

## tasqx daemon

```console
tasqx daemon
```

It stays in this terminal. Press `ctrl-c` to stop it. It says where it listens and
which file it uses:

```text
tasqx daemon: listening on tasqx-default (Ctrl-C to stop)
tasqx daemon: store C:\Users\me\AppData\Roaming\tasqx\tasqx\data\tasks.db
```

It does not start by itself, and no command starts it for you.

## One-shot or daemon?

While the daemon runs, your other commands use it without any option. You see no
difference. When it does not run, each command opens the task file itself.

| | What it does |
|---|---|
| `--no-daemon` | This command opens the file itself, also when a daemon runs |
| `--socket <address>` | This command uses the daemon at this address |

Four commands always open the file themselves: `tasqx api`, `tasqx mcp serve`,
`tasqx chart` and `tasqx report --html`. They refuse `--socket`.

**If you set `TASQX_DB`,** that file is always the one that is used. When the daemon
serves another file, the command leaves the daemon alone. If you also named that daemon
with `--socket` or `TASQX_SOCK`, the command stops and exits with 2.

`tasqx config store` says which file a command would use, and why.

## Socket addresses

You need this only if you run more than one daemon. Each needs its own address:

```console
tasqx daemon --socket tasqx-test --db test.db
tasqx --socket tasqx-test list
```

The address comes from `--socket`, or else from `TASQX_SOCK`, or else it is this:

| System | Address |
|---|---|
| Windows | The named pipe `tasqx-default` |
| Linux | `$XDG_RUNTIME_DIR/tasqx/tasqx.sock`, or else the folder of the task file |
| macOS | `tasqx.sock` in the folder of the task file |

## Running it

**Stop when it is not used.** By default the daemon never stops by itself. Let it stop
after 30 minutes without work:

```console
tasqx config set daemon.idle_timeout 30
```

A daemon with a connected program, or with a reminder that is close, keeps running.

**How many programs.** At most 64 programs can be connected at the same time. The next
one gets an error that says `client limit`.

**Tokens as they are used.** With `tasqx config set otlp.enabled true`, the daemon also
receives token counts from an agent, on `127.0.0.1` port 4318.
[Token accounting](../guides/token-accounting.md#the-otlp-receiver) has the settings
for the agent.
