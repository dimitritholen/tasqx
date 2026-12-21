# Dashboard and Live View

Two ways to watch your work instead of querying it, and the daemon that makes
the live one possible.

## Screens and pipes

Six commands open a screen instead of printing a table, and each answers a
pipe in its own way. `tasqx pick`, `tasqx dashboard` and `tasqx config edit`
refuse one outright rather than write escape codes into it.
`tasqx memory list` and `tasqx notes` print their one-line-per-row tables
instead, and
`tasqx watch` prints each update as it arrives rather than repainting a screen
— it needs a running daemon either way. `tasqx board` is the same live view in
a browser.

| Command | What it opens |
|---|---|
| `tasqx pick` | browse tasks, search them, read one, start one |
| `tasqx dashboard` | the overview, and what a bare `tasqx` opens |
| `tasqx config edit` | settings, previewing a theme as you move over it |
| `tasqx memory list` | your docs, with the one under the cursor beside them |
| `tasqx notes` | your notes: read, archive, promote or remove one |
| `tasqx watch` | your queue, redrawn on every change (needs a daemon) |

`tasqx list` never opens a screen. It is the verb that always prints the
table, on a terminal and through a pipe alike.

## tasqx dashboard

*Alias: `dash`*

A full-screen overview of everything: your tasks, your projects, a burndown,
recent activity, effort and token spend — seven panels (`tasks`, `projects`,
`burndown`, `pulse`, `effort`, `tokens`, `activity`) over one snapshot, with a
header that counts what matters
(`17 open · 1 active · 2 overdue · 3 blocked · 8 done/week`).

| Command | What it does |
|---|---|
| `tasqx` | On a terminal, a bare `tasqx` opens the dashboard |
| `tasqx dashboard` | The same screen, spelled out |
| `tasqx --json dashboard` | The panel data as one JSON document, no screen |

- It's read-only, with two exceptions: `p` opens the task browser,
  [`pick`](Working-on-Tasks.md#tasqx-pick). Enter there reads a task, and `s`
  starts it and brings you back. `N` opens the
  [notes browser](Notes.md#the-notes-browser), where a note can be archived,
  promoted or removed; closing it brings you back. `q`, Esc and Ctrl-C all
  close the dashboard.
- Blocked work stays visible here, which is the point: the default task list
  hides it. There is no BLOCKED panel: the NOW, NEXT UP, DUE, BLOCKED and RECENT
  panels were folded into the one TASKS panel, so a blocked task keeps its row
  there (and its `"blocked": true` under `--json`), and the header counts them
  (`3 blocked`).
- Each TASKS row is one line: the ID, the priority letter (`H`, `M` or `L`, or
  a blank), the title and, at the right, the one
  thing that decides what to do with it now: `▶ 12m` while it runs (how long
  this run has gone, not its total), `blocked`, `! overdue`, or its deadline.
  The selected task shows its whole title and a line under it with its
  urgency, estimate and tags. For a running task that line says
  `Running 12m`, since when, its deadline and its estimate.
- `--json` is not the screen in text. The document carries a payload for four
  of the seven panels — `tasks`, `projects`, `burndown` and `tokens` — beside the
  `status` header it always writes and a `panels` array naming what you asked
  for. `pulse`, `effort` and `activity` are drawn from the screen's own model,
  so `tasqx --json dashboard --panels pulse,effort,activity` is a valid request
  that answers with no panel payload at all.
- The charts say what they know and leave out what they don't:
  - **Burndown** draws open work as a thick line and its scope (open, plus what
    got done since the window's first day) as a thin one above it. The space
    between them is what got done. Cancelled tasks are in neither.
  - **Pulse** is three figures, each with how it moved and its days as a small
    chart: tasks done in seven days, tasks open, and the median time from
    creation to done over fourteen days. The small charts start at zero. Days
    are UTC days. The header's `done/week` counts the same seven, while
    `done_week` in `--json` is the last 168 hours.
  - **Projects** and **effort** compare projects with a bar each: open tasks,
    and the estimate left on them. A project with no estimate says `no est`.
  - **Activity** is tasks done per day, a week per column and a weekday per
    row, up to a year. A dot is a day nothing was done; a brighter square is a
    busier day. In a low panel each row is a run of days instead.
  - Days before your first task are blank, not zero.
- On a terminal without braille (the Linux console, the old Windows console
  window) the burndown is a solid area. Without colour, or with too few to keep
  the steps apart, the activity squares become `░▒▓█`.
- The task list always gets the full width. On a wide window (96×28 and
  up) projects and activity sit under it, with burndown, pulse, effort and tokens
  side by side under those. On a narrow one the list fills the screen, and `2`–`7`
  (or Tab) show each other panel in its place, `1` brings the list back. The
  bottom line then says which rows of the list are on screen and which
  numbers open what. On projects, the most urgent tasks of the project under
  the cursor are listed too; Enter prints that project's list and `p` opens
  `pick` in it. Below 56×14 the dashboard won't open.
- Configure it under `[dashboard]` in the config: which panels, in what order,
  refresh mode and time window (`tasqx config list` shows the options).

**For scripts and agents:** the dashboard only opens when both stdin and
stdout are an interactive terminal. Piped, redirected, or with `--json`, a
bare `tasqx` prints the plain task table instead. But an agent or harness that
allocates a pty looks interactive, and a bare `tasqx` there opens a
full-screen program that waits for a keypress. So in anything automated, spell
the verb: `tasqx list` always means the table.

## tasqx watch

A task list that redraws itself the moment anything changes — from another
terminal, from an AI agent, from anywhere.

| Command | What it does |
|---|---|
| `tasqx daemon` | In one terminal: the server |
| `tasqx watch project:work` | In another: the live view |

`watch` subscribes to a [daemon](AI-Agents-and-Automation.md#tasqx-daemon) and
re-renders on every `task.changed` push; the daemon pushes a notification on
every write. It takes a [filter](Finding-Tasks.md#the-filter-language),
defaulting to the working set, and any filter narrows what it follows. Ctrl-C
stops it. It needs a running daemon and will never auto-spawn one — it hints
instead:

```console
$ tasqx watch --socket nope
tasqx watch: no daemon reachable at nope
hint: start one with `tasqx daemon` (add `--socket nope` to match)
```

On a terminal it fills the window and follows it when you resize it: the
filter and a summary at the top, then one line per task, most urgent first,
with its running clock, `blocked`, `! overdue` or its deadline at the right.
A queue over several projects names each task's project beside that, from 120
columns or when every title fits next to it.
When the queue is longer than the window, the line above the bottom says which
part you see (`1–11 of 44`). The top right says `live`, or `reconnecting…`
while the daemon is away; the last tasks stay on screen until it is back. The
queue is also read again every minute, so a filter such as
`due.before:tomorrow` stays right past midnight.
Through a pipe it prints the table once and
then streams one line per event — so it composes with everything else in your
shell:

```console
$ tasqx watch --socket tasqx-docsdemo | cat
$ # ... meanwhile, in another shell:
$ #   tasqx --socket tasqx-docsdemo add "Wire up the docs page ..."
$ #   tasqx --socket tasqx-docsdemo done 3
4 tasks · 1 overdue

  ID          URG  TASK                         PROJECT     DUE        TAGS
   1  H ▄▄▄▄ 15.7  Ship the v1 JSON API freeze  work.tasqx  Fri        +api +release
   3  - ▄▄▄▄ 12.0  Renew the TLS cert           work.tasqx  yesterday  +ops
   5  - ▄▄▃▁  8.9  Water the plants             home        Fri
   2  - ▄▄▂▁  7.1  Write the user guide         work.tasqx  Mon        +docs
task.changed op=add short_id=6
task.changed op=done short_id=3
```

Leave it open on a second monitor while an agent works through your backlog —
you see every task start, complete and unblock as it happens.

## tasqx board

The same live view in a browser: a kanban with a column per state, updating as
tasks change, where you move a task by dragging its card.

| Command | What it does |
|---|---|
| `tasqx board` | Print the board's URL and open it in your browser |
| `tasqx board --no-open` | Print the URL only |
| `tasqx board --port 8123` | Serve on a fixed port (or set `board.port`) |
| `tasqx board --scope read` | Serve the same board with every change refused |

Like `watch`, `board` needs a running
[daemon](AI-Agents-and-Automation.md#tasqx-daemon). Ctrl-C stops it.

The columns are the states tasqx already derives, each headed by the filter
that fills it: **Triage** `status:triage` (proposals), **Backlog**
`status:backlog`, **Blocked** `@blocked` (which never holds a proposal), **Ready**
`@working`, **Active** `status:active` (one at a time) and **Done**
`completed.after:-7d`. Inside a column cards are ordered by urgency, on the
same scale and in the same three bands as `tasqx list`; a `▶` marks the running
task and `⊘` a blocked one. A card opens (click, or Enter) into its checks,
blocked-by list and opening note. The search box filters by title, tag, project
and id, and the lanes menu groups a column by project or by priority. The page
follows your terminal theme, light or dark by your system setting, and shows
**daemon · offline** if the connection drops.

Keys: `j`/`k` move between cards, `h`/`l` between columns, Enter opens, `/`
searches, Esc closes, `s` starts the focused card and `d` completes it.

**Moving a task.** Drag a card to another column and the board sends the same
command you would type:

| Drop on | From | What runs |
|---|---|---|
| Active | any | `tasqx start` (the running task stops, as it always does) |
| Done | any | `tasqx done` |
| Ready | Active | `tasqx stop` |
| Ready | Done | `tasqx reopen` |
| Ready | Backlog | clears its wait and scheduled dates |
| Backlog | Ready | waits a week (change the date with `tasqx modify`) |
| Blocked | — | refused: a task is blocked by its dependencies, not by a drag |
| any | Triage | refused: settle a proposal with `tasqx accept`, `decline` or `duplicate`; the board never starts one |

While you drag, a tray appears under the card: drop on **H**, **M** or **L**
to set the priority, **clear** to remove it, or **cancel** to cancel the task.
Within a column cards stay ordered by urgency; there is no manual order to drag
into. Every drag has a button in the card's panel (click it, or Enter), which
is also how you move a task on a touch screen.

A message at the bottom says what happened in the command's own words — which
task a start stopped and after how long, which tasks a completion unblocked —
with **Undo** for a stop, completion, cancel or priority/date change. Undo is
`tasqx undo` with one extra condition: it only takes back your drag if nothing
has been written since, so it can never undo someone else's change. A start or
reopen is undone by dragging the card back.

If something else changed the task after the board drew it — you, in a
terminal, or an agent — the drop is refused, nothing is written, and the board
says "another session changed it" and shows the task as it now is. Every change
the board makes is recorded with `board` as its actor, so `tasqx api
event.list` tells a drag apart from a command or an agent.

**Editing a card.** The panel is a form too. Tick or untick a check, add a note,
change the due date, estimate, wait or scheduled date, set the priority, and add
or remove a dependency; each change is one command with the card's revision, so
a task changed elsewhere since is refused rather than overwritten, and the
footer always shows the revision as it now is. A note goes into the same search
as every annotation (`tasqx memory search`), so name files and symbols in it.
Adding or removing a dependency moves the card between **Blocked** and its
other column without a drag. Titles and project moves stay with the CLI. Undo
covers a note, a removed dependency and a field change; a tick or an added
dependency is changed back by hand.

`--scope read` serves the board for a wall screen or a standup: no drag, no
buttons, and the server refuses any change that is sent anyway.

**Who can reach it.** The board binds `127.0.0.1` and nothing else, so it is
never reachable from another machine. On a shared computer another user could
still connect to a loopback port, so the page is also behind a random secret
token: the URL `tasqx board` prints carries it once, the browser trades it for
a cookie, and every other request without that cookie is refused. Requests
from another website, or under a hostname other than `127.0.0.1` or
`localhost`, are refused too, which is what stops a web page you are browsing
from reading or changing your backlog through your own browser. The server
forwards only the handful of commands a drag needs, each carrying the revision
the card was drawn at. The board is single-user
and local. Put it behind a reverse proxy and authentication is the proxy's job.

Without a fixed port, each run takes a free port and a fresh token. With one
(`--port`, or `board.port` in the config) the token is kept in a file next to
`config.toml`, readable only by you, so a bookmark of the printed URL keeps
working after a restart.

The page is one self-contained file: nothing is fetched from the internet.

## The daemon

The daemon is optional. It holds one database connection, serves the JSON API
over a local socket to many concurrent clients, pushes change notifications, and
runs the reminder scheduler. The CLI never requires it. The agents page covers
the rest of it, including the OTLP receiver:
[`tasqx daemon`](AI-Agents-and-Automation.md#tasqx-daemon).

### One-shot or daemon?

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

### Socket addresses

Resolution order: `--socket`, then `$TASQX_SOCK`, then the platform default.

| Platform | Default |
|---|---|
| Windows | The named pipe `tasqx-default` |
| Linux | `$XDG_RUNTIME_DIR/tasqx/tasqx.sock` (falls back to the data dir) |
| macOS | `<data dir>/tasqx.sock` — macOS has no runtime dir |

### Running it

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
