# The daemon

The daemon is `tasqx` running all the time in the background of your work. Most
commands do not need it. Start it when you use:

- the [desktop app](Desktop-App.md)
- [`tasqx watch`](Dashboard-and-Live-View.md#tasqx-watch) or
  [`tasqx board`](Dashboard-and-Live-View.md#tasqx-board)
- [reminders](Dates-Reminders-and-Recurrence.md#reminders)
- [token measurement](../guides/token-accounting.md#turn-it-on) from agent logs
- [automatic sync](Syncing-Between-Machines.md#sync-by-itself)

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

It does not start by itself, and no command starts it for you. The desktop app does not
start it either.

### Start it when you sign in

You need this only if you want reminders or automatic sync without thinking of it. tasqx
does not set it up for you.

**If you set `TASQX_DB` in your shell,** a daemon that starts this way does not know that. It
opens the default task file, and yours gets no reminders and no automatic sync. So name your
task file with `--db` in the steps below. `tasqx config store`, in your shell, says which file
that is. Always write the full path, from the drive or the first `/`. If you set a short one,
such as `my-tasks.db`, `tasqx config store` prints it short too, and a daemon that starts in
another folder would open another file. Put quotes around the path, as below. Without them, a
path with a space in it does not work.

**Windows.** Press `Win`+`R`, type `shell:startup` and press Enter. In the folder that opens,
make a shortcut to `tasqx daemon`, or to `tasqx daemon --db "C:\Users\me\my-tasks.db"` for a
task file of your own. It opens a window when you sign in. Leave that open, or
minimize it.

**Linux with systemd.** Save this as `~/.config/systemd/user/tasqx.service`, with the path
that `command -v tasqx` prints:

```ini
[Service]
ExecStart=/usr/local/bin/tasqx daemon

[Install]
WantedBy=default.target
```

For a task file of your own, the line is
`ExecStart=/usr/local/bin/tasqx daemon --db "/home/me/my-tasks.db"`. Then run
`systemctl --user enable --now tasqx`.

**macOS.** Save this as `~/Library/LaunchAgents/tasqx.plist`, with the path that
`command -v tasqx` prints:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>tasqx</string>
  <key>ProgramArguments</key>
  <array><string>/opt/homebrew/bin/tasqx</string><string>daemon</string></array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
```

For a task file of your own, name it in the list of `ProgramArguments`. Here the path needs no
quotes:

```xml
  <array>
    <string>/opt/homebrew/bin/tasqx</string><string>daemon</string>
    <string>--db</string><string>/Users/me/my-tasks.db</string>
  </array>
```

Then run `launchctl load ~/Library/LaunchAgents/tasqx.plist`.

A daemon that starts this way does not have the `PATH` of your shell. For automatic sync it
also finds the connector, `tasqx-remote-dir` or `tasqx-remote-r2`, in the folder where `tasqx`
is.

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

On Windows all users of a computer share the names of pipes. If another user has yours, tasqx
sends nothing to it and says so. Choose another name then, with `TASQX_SOCK`, for the daemon
and for the desktop app too.

On Windows, start the daemon in an ordinary terminal. One that runs as administrator can be
used only by programs that also run as administrator.

## Running it

**Stop when it is not used.** By default the daemon never stops by itself. Let it stop
after 30 minutes without work:

```console
tasqx config set daemon.idle_timeout 30
```

A daemon with a connected program, or with a reminder that is close, keeps running. So does
one with [automatic sync](Syncing-Between-Machines.md#sync-by-itself), which works every
5 minutes, as long as that goes well. After a failure it waits longer before it tries again:
up to 30 minutes, or 6 hours when it needs you. The daemon can stop during that wait, and
automatic sync then stops with it until you start the daemon again. The same happens when you
set fewer than 5 minutes here. To keep automatic sync going, leave this at `0`.

**How many programs.** At most 64 programs can be connected at the same time. The next
one gets an error that says `client limit`.

**Tokens as they are used.** With `tasqx config set otlp.enabled true`, the daemon also
receives token counts from an agent, on `127.0.0.1` port 4318.
[Token accounting](../guides/token-accounting.md#the-otlp-receiver) has the settings
for the agent.
