# Find tasks

Five commands show your tasks, each in another way. All of them, except the last
two, take the same [filters](#the-filter-language).

## tasqx list

Short names: `ls`, `l`.

Shows a table of tasks. Without a filter you see the **working set**: the tasks you
can work on now. Tasks that wait for another task, or for a later day, are not in it.

| Command | What it does |
|---|---|
| `tasqx list` | The working set |
| `tasqx list project:work +api` | Every task in `work` with the tag `api` |
| `tasqx list @working project:work` | Only the tasks in `work` you can do now |
| `tasqx list due.before:friday` | Tasks due before Friday |
| `tasqx list --sort due` | The earliest due date first. `-due` turns it around |
| `tasqx list --sort title` | By title. Capitals and accents make no difference |
| `tasqx list --limit 20` | Twenty rows |
| `tasqx list --fields short_id,title,completed` | Only these columns, in this order |
| `tasqx list --json --fields short_id,title,due` | Only these fields, as JSON |
| `tasqx list --holder me` | The working set without tasks that [someone else claimed](Working-on-Tasks.md#tasqx-claim) |

The most urgent task comes first, unless you use `--sort`. `--sort status` follows the
life of a task: triage, backlog, pending, active, done, cancelled. With
`--sort project`, tasks without a project come last.

With `--fields`, a task that has no value for a column shows `-`. When the terminal is
too narrow for a column, a line under the table names it.

**Your own filter replaces the working set.** `tasqx list project:work` also shows
blocked and finished tasks. A STATUS column says which ones. Add `@working` to leave
them out.

A list has at most 100 rows. If there are more, the last line gives the command for
the next page and the command for all of them.

In a script or a pipe, `tasqx` alone does the same as `tasqx list`. In a terminal it
opens the [dashboard](Dashboard-and-Live-View.md).

## tasqx next

Shows the one task to do now: the most urgent task that nothing blocks.

```console
tasqx next
```

Add a filter to look in one place: `tasqx next project:work`.

If active tasks in that place are [without progress](#tasks-without-progress), `next`
names them under its answer.

## Tasks without progress

A task that you started and then forgot stays active. When nothing happens to an active
task for 24 hours, tasqx points it out:

- `tasqx list` and the [dashboard](Dashboard-and-Live-View.md) mark it with `▷` and
  `stalled 3d`: no progress for three days.
- `tasqx list` and `tasqx next` name it in a line, with the commands to finish it, stop
  it or go on. The line names at most three tasks and counts the others.
- `tasqx list @stalled` shows them all.

Progress is anything someone does to the task: a note, a check, a change, a start. A
[claim](Working-on-Tasks.md#tasqx-claim) that is made longer is not progress, and what
tasqx writes by itself is not either. If you are still working on the task, a note
clears the mark:

```console
tasqx annotate 42 "still waiting for the certificate"
```

When someone else has claimed the task, the line says who. Leave that task to them. When
nobody has a claim but someone else started the clock, the line names them. Ask them first
whether the work has stopped. Do the same when the line says that there is no record of
who started it, as after an import without history.

tasqx only tells you. It does not stop or close the task, and it does not change the
time on it. To correct the time, use [`tasqx adjust`](Working-on-Tasks.md#tasqx-adjust).

Another time than 24 hours, or `off`:

```console
tasqx config set tasks.stalled_after 3d
tasqx config set tasks.stalled_after off
```

If the [daemon](The-Daemon.md) was started by an older version of tasqx, restart it
before you look for the mark.

## tasqx agenda

Short names: `ag`, `cal`.

Shows what is coming, day by day.

| Command | What it does |
|---|---|
| `tasqx agenda` | The next 14 days |
| `tasqx agenda --days 3` | The next 3 days |
| `tasqx agenda project:work` | Only this project |

- A task is on the day it is due, or on its scheduled day if that comes first. The
  WHEN column says which.
- Late tasks are always at the top.
- Tasks without a date, or after the last day shown, are counted below the table.
  That line gives the command to see them.
- A day runs from midnight to midnight on your computer.

## tasqx show

Short name: `get`.

Shows everything about one task: the status, the dates, the tags, the notes, the
checks and the tasks it waits for.

```console
tasqx show 42
```

`--card` draws the task in a box of 72 columns. Use it to paste a task into a chat or
a pull request. `--ascii` draws the box with `+`, `-` and `|`, for places that cannot
show the lines.

```console
tasqx show 42 --card
tasqx show 42 --card --ascii
```

`tasqx next` and `tasqx why` take `--card` too.

## tasqx why

Shows how tasqx worked out the urgency of a task. Every list is sorted by that
number.

<!-- fixture: why -->
```console
$ tasqx why 51
#51  Write the migration guide for SDK 3.0

  priority   M           3.9
  deadline   due Mon     8.0
  age        30 days     0.3
  urgency               12.2
```

Three things add up: the priority you gave, how close the due date is, and how old
the task is. tasqx counts again each time you look, so the number rises as the due
date comes closer.

## The filter language

A filter says which tasks you want. `list`, `next`, `agenda`, `pick`, `watch`,
`report`, `chart` and `export` all take one.

| Filter | Shows tasks that |
|---|---|
| `project:work` or `proj:work` | Are in this project |
| `+api` | Have this tag |
| `-api` | Do not have this tag |
| `priority:high` | Have this priority: `high`, `medium`, `low`, or `H`, `M`, `L` |
| `status:pending` | Have this status: `triage`, `backlog`, `pending`, `active`, `done` or `cancelled` |
| `status:any` or `status:all` | Have any status, finished tasks too |
| `due.before:friday` | Are due before this date |
| `due.after:monday` | Are due after this date, or at a time on it |
| `completed.before:friday` | Were finished before the last Friday |
| `completed.after:monday` | Were finished on the last Monday or later |
| `weekly review` | Have both words in the title |
| `'"memory explorer"'` | Have this exact text in the title |
| `title:review` | Have this text in part of the title, so `review` also finds `Reviewing` |
| `@working` | You can work on now: pending or active, and not blocked |
| `@blocked` | Wait for another task |
| `@claimed` | Someone [has claimed](Working-on-Tasks.md#tasqx-claim) |
| `@stalled` | Are active [without progress](#tasks-without-progress) |

Put a space between two filters to ask for both. Use `or` and brackets for a choice:

```console
tasqx list "project:work and (+api or +ui)"
```

**A day in a filter is the whole day.** What is due or finished today is not before
`today`, and `due.after:today` starts tomorrow. A weekday is the next one for `due.`, and the last one for `completed.`: on a
Monday, `completed.after:monday` starts a week ago. What you finished yesterday:

```console
tasqx list "status:done completed.after:yesterday completed.before:today"
```

**A name with a space** needs double quotes, and single quotes around the whole
filter. The single quotes keep your shell from removing the double ones:

```console
tasqx list 'project:"Home Renovation"'
```

A filter that tasqx cannot read stops with an error that names the part it does not
know. So does a project that does not exist. A tag that no task has gives an empty
list.

[Filter grammar](../site/filters.md) has the exact rules.
