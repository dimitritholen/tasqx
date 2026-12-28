# The filter grammar

The exact rules of the filter language. [Find tasks](../wiki/Finding-Tasks.md#the-filter-language)
is the short version. Commands, the JSON API and the MCP tools all use the same
filters.

## Predicates

| Filter | Shows tasks that |
|---|---|
| `+api` | Have the tag `api`. Upper and lower case are the same |
| `-api` | Do not have the tag `api` |
| `project:work` | Are in the project `work`. `proj:work` is the same |
| `priority:high` | Have this priority: `H`, `M`, `L`, or `high`, `medium`, `low` |
| `status:pending` | Have this status: `triage`, `backlog`, `pending`, `active`, `done` or `cancelled` |
| `status:any` | Have any status. `status:all` is the same |
| `weekly review` | Have each of these words in the title, in upper or lower case |
| `"memory explorer"` | Have this text in the title |
| `title:review` | Have this text in part of the title, so `review` also finds `Reviewing`. Use it for a word that is also a filter |
| `@working` | Are pending or active, and not blocked |
| `@blocked` | Are open and wait for a task that is not finished. `+blocked` and `status:blocked` are the same |
| `@claimed` | Are claimed by someone now |
| `@stalled` | Are active, and [without progress](../wiki/Finding-Tasks.md#tasks-without-progress) for longer than `tasks.stalled_after` |
| `due.before:<date>` | Are due before this day or moment. Before `eod`, `eow`, `eom` or `eoy` includes that day |
| `due.after:<date>` | Are due after this day or moment, or at a time on this day. After `today`, `eod`, `eow`, `eom` or `eoy`, nothing on that day |
| `completed.before:<date>` | Were finished before this day or moment |
| `completed.after:<date>` | Were finished on this day or later, or after this moment |

`<date>` is anything `due:` takes: `tomorrow`, `friday`, `2026-07-25`, `eom`,
`"in 3 days"` or `2026-07-20T17:00`. A day and a time are the ones on your computer. See
[Dates and reminders](../wiki/Dates-Reminders-and-Recurrence.md#writing-a-date).

`@working` leaves out one more group when you choose work with it: `next`, `pick` and
`list --holder` skip tasks that someone else has claimed. Archived projects are left
out too, unless you name the project.

## Combining

A space means "and". You can also write `and` and `or`, in upper or lower case, and
use brackets:

<!-- fixture: list-or -->
```console
$ tasqx list "(+docs or +ops) and status:pending"
```

## Values with spaces

Put double quotes around a value with a space. Your shell removes double quotes, so
put single quotes around the whole filter:

```console
tasqx list 'project:"Home Renovation" and +paint'
```

- Between double quotes, spaces, brackets and the words `and` and `or` have no
  special meaning.
- Write `\"` for a double quote and `\\` for a backslash.
- A tag has no spaces, so it needs no quotes.

Without the quotes, `project:Home Renovation` means the project `Home` and the word
`Renovation` in the title. If there is no project `Home`, tasqx stops and says so.

The same rule holds when you add a task. The project must exist:

```console
tasqx init "Home Renovation"
tasqx add 'Paint the hall project:"Home Renovation"'
```

## What is refused

- **A word that looks like a filter and is not one**, such as `colour:red`. The error
  names it. tasqx never ignores part of a filter, because you would see the wrong
  tasks.
- **An unknown status, priority or date.** The error lists what you can write.
- **An unknown project.** The command exits with 4.
- **A bracket that is not closed**, or an `or` with nothing after it.

An unknown tag is not refused. It matches no task.

## Dates are moments

`due.before:` compares moments, not text. `2026-07-17T00:00:00Z` and
`2026-07-17T02:00:00+02:00` are the same moment.

A day, such as `today` or `2026-07-17`, is the whole day on your computer. What is due or
finished today is not before `today`. A weekday is the next one for `due.`, and the last
one before today for `completed.`. With a time it is a moment, also at midnight:
`2026-07-17T00:00:00Z` is not the day `2026-07-17`.

## The grammar

<!-- generated: filter-grammar -->

## Where the grammar stops

A filter chooses tasks. It does not calculate. For more,
[export your tasks as JSON](../wiki/Import-and-Export.md) and use a tool such as `jq`.
