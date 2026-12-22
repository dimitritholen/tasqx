# Dashboard and live view

See your tasks on a full screen. The dashboard shows everything at once. `watch` and
`board` change on their own when a task changes.

## Screens and pipes

Six commands open a screen in a terminal:

| Command | What it opens |
|---|---|
| `tasqx dashboard` | All your tasks and charts |
| [`tasqx pick`](Working-on-Tasks.md#tasqx-pick) | A list to read a task and start it |
| [`tasqx config edit`](Settings-and-Themes.md#tasqx-config) | Your settings |
| [`tasqx memory list`](Memory.md#tasqx-memory-list) | Your documents |
| [`tasqx notes`](Notes.md#the-notes-browser) | Your notes |
| `tasqx watch` | Tasks that change live |

A pipe cannot show a screen. There, `dashboard`, `pick` and `config edit` refuse to
start. `memory list` and `notes` print a table, and `watch` prints a line for each
change.

`tasqx board` opens in your browser. `tasqx list` never opens a screen.

Press `?` on any screen to see all its keys.

## tasqx dashboard

Short name: `dash`.

<!-- fixture: dashboard -->
```text
┌tasqx · 17 open · 1 active · 1 overdue · 1 blocked · 2 triage───────────┐
├──1─▸TASKS ───────────────────────────── by urgency · auto-refresh on ──┤
│  ▍ infra — 3 open · 1 overdue                                          │
│▸ #47 H Renew the TLS certificate for api.example.dev         ! overdue │
│        18.1  ·  1h estimate  ·  +ops  ·  due 2d ago                    │
```

| Command | What it does |
|---|---|
| `tasqx` | Opens the dashboard, in a terminal |
| `tasqx dashboard` | The same |
| `tasqx --json dashboard` | Prints the data and opens nothing |

The top line counts your tasks. Below it are seven panels:

| Key | Panel | What it shows |
|---|---|---|
| `1` | `tasks` | Every open task, blocked tasks too. At the right: how long it runs, [`stalled`](Finding-Tasks.md#tasks-without-progress), `blocked`, `overdue` or the due date |
| `2` | `projects` | Open tasks for each project |
| `3` | `burndown` | Open tasks over time. The space between the two lines is work you finished |
| `4` | `pulse` | Tasks done in 7 days, tasks open now, and the usual time from adding to finishing |
| `5` | `effort` | The estimated work left for each project |
| `6` | `tokens` | Tokens used by agents |
| `7` | `activity` | Tasks done on each day |

On a wide window you see all panels. On a small one you see the task list. Press `2` to
`7` for another panel, and `1` to go back. The window must be at least 56 columns wide
and 14 rows high.

| Key | What it does |
|---|---|
| `j`, `k` or the arrows | Move down and up |
| `enter` | Read the task under its own row. `esc` puts the list back |
| `p` | Open [`pick`](Working-on-Tasks.md#tasqx-pick) on the task you were on. `s` there starts a task and brings you back to it |
| `N` | Open your [notes](Notes.md#the-notes-browser) |
| `s` | Sort by urgency, due date or last change |
| `w` | Change the number of days in the charts |
| `q` | Leave |

You cannot change a task on the dashboard itself. The [settings](Settings-and-Themes.md)
that start with `dashboard.` choose the panels, their order and how often the screen
refreshes.

**In a script or an agent, always write `tasqx list`.** `tasqx` alone opens the
dashboard when both stdin and stdout are a terminal. Some tools give their commands a
terminal of their own, a pty. There, `tasqx` alone waits for a key that never comes. In
a pipe, `tasqx` alone prints the task table.

`tasqx --json dashboard` has the data of four of the seven panels: `tasks`,
`projects`, `burndown` and `tokens`.

## tasqx watch

A task list that changes as soon as a task changes, in this terminal or in another
one. It needs the [daemon](The-Daemon.md).

In one terminal:

```console
tasqx daemon
```

In another:

```console
tasqx watch
```

Add a [filter](Finding-Tasks.md#the-filter-language) to follow part of your tasks:
`tasqx watch project:work`. Press `ctrl-c` to stop.

The top right says `live`, or `reconnecting…` when the daemon is away. The list stays
on the screen and goes on when the daemon is back.

In a pipe, `watch` prints the table once, and then one line for each change:

```text
task.changed op=add short_id=6
task.changed op=done short_id=3
```

Without a daemon you get this:

```console
$ tasqx watch --socket nope
tasqx watch: no daemon reachable at nope
hint: start one with `tasqx daemon` (add `--socket nope` to match)
```

## tasqx board

Your tasks as cards in the browser. You move a task by dragging its card. It needs the
[daemon](The-Daemon.md) too.

| Command | What it does |
|---|---|
| `tasqx board` | Opens the board, and prints its address |
| `tasqx board --no-open` | Only prints the address |
| `tasqx board --port 8123` | Uses this port. The setting `board.port` does the same |
| `tasqx board --scope read` | Shows the board, and refuses every change |

Press `ctrl-c` in the terminal to stop it.

### The columns

| Column | Tasks in it |
|---|---|
| Triage | [Proposals](Working-on-Tasks.md#tasqx-triage) that wait for your answer |
| Backlog | Tasks that wait for a day |
| Blocked | Tasks that wait for another task |
| Ready | Tasks you can work on now |
| Active | The task that is running |
| Done | Tasks finished in the last 7 days |

The most urgent card is at the top. The search box looks in titles, tags, projects and
numbers. You can also group the cards by project or by priority.

### Move a card

| Drop it on | What happens |
|---|---|
| Active | The task starts. The one that was running stops |
| Done | The task is finished |
| Ready | A running task stops. A finished task opens again. A task in Backlog loses its wait and scheduled dates |
| Backlog | The task waits for a week |
| Blocked | Nothing. A task is blocked only by [another task](Working-on-Tasks.md#dependencies) |

While you drag, a row below the card lets you set the priority or cancel the task. You
cannot drag a card out of Triage. Use `tasqx accept`, `decline` or `duplicate`.

A message at the bottom says what changed, often with **Undo**. If someone else
changed the task first, the board changes nothing and shows you the task as it is now.

### Change a card

Click a card, or press `enter`, to open it. There you can:

- mark a check
- add a note
- change the dates, the estimate and the priority
- add or remove a task it waits for

Change the title and the project in the terminal, with
[`tasqx modify`](Adding-and-Editing-Tasks.md#tasqx-modify).

| Key | What it does |
|---|---|
| `j`, `k` | Next and previous card |
| `h`, `l` | Column to the left and to the right |
| `enter`, `esc` | Open and close a card |
| `s` | Start |
| `d` | Finish |
| `/` | Search |

### Who can open it

Only your own computer. The board is at `127.0.0.1`, and the address holds a secret
key. Another user or a web page without that key is refused.

Each time you start the board you get a new address. With a fixed port the address
stays the same, so you can keep a bookmark.

The page loads nothing from the internet.
