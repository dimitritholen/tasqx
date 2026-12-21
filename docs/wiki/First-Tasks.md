# First tasks

Make a project, add a few tasks, see what to do first, and finish one. You need
`tasqx` [installed](Getting-Started.md) and a terminal. Type each command yourself:
your screen shows the same thing, with your own dates.

## The whole loop is four commands

1. `tasqx init work` makes a project.
2. `tasqx add Buy milk` adds a task.
3. `tasqx next` shows the one task to do now.
4. `tasqx done 1` finishes task 1.

The rest of this page goes through them one by one.

## Make a project

A project is a name that keeps tasks together. It makes no folder.

<!-- fixture: first-init -->
```console
$ tasqx init work
work
created   now your default project
```

Your first project becomes the default. New tasks go there unless you say
otherwise.

## Add a task

Write the task after `add`. You can put the due date, the priority and a tag in the
same line:

<!-- fixture: first-add -->
```console
$ tasqx add 'Ship the pricing page due:friday !high +web'
▌ #1  Ship the pricing page
▌ added   H ▄▄▄▄ 16.6   work   due Fri   +web
```

tasqx took three things out of the title:

- `due:friday` is the day it must be done.
- `!high` is the priority. You can use `!high`, `!medium` and `!low`.
- `+web` is a tag, a label you can search for.

What is left is the title. `#1` is the task's number. You use that number in every
other command.

Keep the single quotes around the line. Without them, or with double quotes, your
shell can change characters such as `!` before tasqx sees them.

Add two more:

<!-- fixture: first-add-plain -->
```console
$ tasqx add "Buy milk due:tomorrow"
▌ #2  Buy milk
▌ added   - ▄▄▄▃ 11.5   work   due tomorrow
```

<!-- fixture: first-add-flag -->
```console
$ tasqx add "Renew the TLS certificate +ops" --due -1d
▌ #3  Renew the TLS certificate
▌ added   - ▄▄▄▄ 12.0   work   due yesterday   +ops
```

The last one uses an option, `--due`, instead of `due:` in the title. Both do the
same. An option goes **outside** the quotes, or it becomes part of the title. `-1d`
means one day ago, so this task is late.

[Add and edit tasks](Adding-and-Editing-Tasks.md) has everything a task can hold.

## Look at the working set

`tasqx list` shows the tasks you can work on now, the most urgent first:

<!-- fixture: first-list -->
```console
$ tasqx list
@working   3 tasks · 1 overdue

  ID          URG  TASK                       PROJECT  DUE        TAGS
   1  H ▄▄▄▄ 16.6  Ship the pricing page      work     Fri        +web
   3  - ▄▄▄▄ 12.0  Renew the TLS certificate  work     yesterday  +ops
   2  - ▄▄▄▃ 11.5  Buy milk                   work     tomorrow
```

The first line says how many tasks there are, and how many are late. The number
under `URG` is the urgency. tasqx works it out from the priority, the due date and
the age of the task. The letter before it is the priority you gave.

Ask why a task has its place:

<!-- fixture: first-why -->
```console
$ tasqx why 1
#1  Ship the pricing page

  priority   H                 6.0
  deadline   due Fri          10.6
  age        created today     0.0
  urgency                     16.6
```

And ask for only the first one:

<!-- fixture: first-next-three -->
```console
$ tasqx next
next    #1  Ship the pricing page
        H ▄▄▄▄ 16.6   work   due Fri   +web
        tasqx start 1  ·  tasqx why 1
```

## Work it, finish it

`start` marks a task as active and starts a clock. You can skip it.

<!-- fixture: first-start -->
```console
$ tasqx start 1
▌ #1  Ship the pricing page
▶ started   H ▄▄▄▄ 16.6   work   due Fri   +web
```

`done` finishes the task and stops the clock:

<!-- fixture: first-done-three -->
```console
$ tasqx done 1
▌ #1  Ship the pricing page
▌ done today   work   due Fri   +web
note: no token counts were self-reported
```

The line about tokens is for AI agents. You can ignore it.

Finished by mistake? `tasqx undo` puts the task back.

## What to read next

- Type `tasqx` with nothing after it. It opens the
  [dashboard](Dashboard-and-Live-View.md), a full screen with all your tasks. Press
  `q` to leave.
- [Dates and reminders](Dates-Reminders-and-Recurrence.md): "friday", "in 3 days",
  "every 2 weeks".
- [Find tasks](Finding-Tasks.md): lists for one project, one tag or one week.
- [Connect your agent](Connect-Your-Agent.md): let Claude Code, Codex CLI or
  Gemini CLI work on the same tasks.

## Getting help

The full documentation is inside the program. You can read it without a network
connection.

### Per-command help

Put `-h` after any command for its options and examples:

```console
tasqx add -h
```

### tasqx manual

Short name: `man`.

The guide in your terminal.

| Command | What it does |
|---|---|
| `tasqx manual` | Lists the topics and commands |
| `tasqx manual add` | Opens the page about `add` |
| `tasqx manual filters` | Opens the topic about filters |

`projects` and `daemon` are both a command and a topic. You get both pages.

### tasqx docs

This site as one HTML file, opened in your browser. It loads nothing from the
internet.

| Command | What it does |
|---|---|
| `tasqx docs` | Opens it in the browser |
| `tasqx docs --out guide.html` | Writes the file and opens nothing |

### tasqx about

Who made tasqx, links to the author and to the project, the build you have, and
the file your tasks are in. It opens no file and no connection.

```console
tasqx about
```

Name the `build` line when you report a bug. `tasqx --version` prints the same.

`tasqx about --notices` prints the licences of the language model that is built in
for [memory search](Memory.md#tasqx-memory-search).
