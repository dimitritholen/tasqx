# Add and edit tasks

Write a task down in one line, and change it later. You can put the details in the
title or use options. Both do the same.

## tasqx add

Short names: `a`, `new`.

Makes a task. A title is enough:

```console
tasqx add Buy milk
```

Details can go in the same line:

```console
tasqx add 'Ship the release due:friday +api !high est:4h'
```

| Write | To set |
|---|---|
| `+api` | The tag `api` |
| `project:work` or `proj:work` | The project. It must exist |
| `!high`, `!medium`, `!low` | The priority. `!H`, `!M` and `!L` work too |
| `due:friday` | The day it must be done |
| `scheduled:friday` or `sched:friday` | The day you can start. It stays out of the way until then |
| `wait:monday` | Hides the task until that day |
| `est:4h` or `estimate:4h` | How long you think it takes: `90m`, `1h30m`, `2d` |
| `repeat:"every 2 weeks"`, `every:` or `recur:` | How often it comes back |
| `remind:-1h` | A reminder, here one hour before the due time |

A phone number such as `+31612345678` or `+31 6 12345678` is not a tag. It stays in
the title.

Put single quotes around the line. Without quotes your shell may change `!` or split
`"every 2 weeks"` into three words.

Every detail has an option too, such as `--due friday`, `--tag api` and
`--priority H`. Options go outside the quotes.
[Dates and reminders](Dates-Reminders-and-Recurrence.md) lists the dates you can
write.

A task without a project goes to your default project.
[`tasqx use`](Projects.md#tasqx-use) changes the default.

If the project already has an open task that looks like the new one, `add` adds the
new one anyway and names the other:

```text
note: looks like open task #4 "Buy milk" (similarity 0.924)
```

With `--json` those tasks are in `similar`, three at most.

## tasqx modify

Short names: `mod`, `m`, `edit`.

Changes a task. It takes the same details as `add`:

| Command | What it does |
|---|---|
| `tasqx modify 42 due:friday '!high'` | Sets the due date and the priority |
| `tasqx modify 42 Fix the login bug` | Replaces the title |
| `tasqx modify 42 --clear due` | Removes the due date |

When the title changes, the old one is printed under the task, after `was`.

To change several tasks, name their numbers and make the change with flags:

```console
tasqx modify 42 43 --priority L --due friday
```

All of them change, or none does, and one `tasqx undo` takes it back. Put the numbers
together, before the flags. A due date with a sign, such as `--due +1w`, needs one task at a
time, and so do `--expected-rev`, `--holder` and `--force-claim`. A title that
starts with a number goes in quotes: `tasqx modify 42 "3 apples"`.

A range or a filter works too, and asks before it changes anything, as
[`tasqx done`](Working-on-Tasks.md#tasqx-done) does:

```console
tasqx modify +old --priority L
```

Every word after a filter is part of that filter. So `+old` chooses tasks here. To add a tag,
use the flag `--tag`.

To move a due date from where it is, use `--move-due` with days, weeks, months or years:

```console
tasqx modify 42 43 --move-due 1w
tasqx modify +old --move-due -2d
```

Each task moves from its own date. A due day stays a day, and a due time stays the same time
on the clock. A reminder such as `-1h` moves along; `scheduled` and `wait` do not. When you
type the number of a task without a due date, nothing is changed and the command names that
task. A range or a filter leaves such tasks out, and the question says how many.

`modify` refuses a detail without a value, such as `due:`. Nothing changes then.

To remove a value, use `--clear`. You can repeat it:

```console
tasqx modify 42 --clear due --clear remind
```

`--clear` works for: `project`, `priority`, `due`, `scheduled`, `wait`,
`remind`, `recurrence`, `estimate`, `tracked`, `budget_tokens`. To remove a tag,
use [`tasqx untag`](#tasqx-untag).

You cannot set the status with `modify`. Use `start`, `stop`, `done`, `cancel` and
`reopen` from [Work on tasks](Working-on-Tasks.md).

**In a script,** `--expected-rev` stops you from writing over someone else's change.
Give the `_rev` you read with `tasqx show 42 --json`. If the task changed since
then, `modify` changes nothing and exits with 5.

## What a write prints

Every command that changes a task prints the task, and what changed in bold:

<!-- fixture: start-echo -->
```console
$ tasqx start 49
▌ #49  Fix token refresh race on Android
▶ started   H ▄▄▄▄ 17.0   mobile   due tomorrow 17:00   +bug   est 4h
```

The mark at the left is the state of the task: `▶` is running, `⊘` is blocked, and
`▌` is anything else.

If the change also affects another task, that task gets its own line:

<!-- fixture: done-unblock-echo -->
```console
$ tasqx done 50
▌ #50  Rate-limit the /search endpoint
▌ done today   api   due Sat   +perf   est 3h
  #51  unblocked · Write the migration guide for SDK 3.0
```

In a pipe the marks are plain letters: `*` for running and `B` for blocked. With
`--json` you get the data instead.

## tasqx check

A check is something that must be true before the task is really done.

| Command | What it does |
|---|---|
| `tasqx check add 42 the notes name every breaking change` | Adds a check to task 42 |
| `tasqx check set 42 2 passed --evidence "cargo test: 0 failed"` | Marks the second check as passed, and says why |
| `tasqx check set 42 2 failed` | Marks it as failed |
| `tasqx check rm 42 2` | Removes it |

`tasqx show 42` numbers the checks. You can also use a check's full id.

**You or your agent decide whether a check passed.** tasqx does not run anything. It
stores the check and the evidence as you typed them.

You can finish a task that still has an open or failed check. `tasqx done` then
says so, and `tasqx report --outcomes` counts the task as unproven.

If the work failed a check, mark it `failed` and keep it. Remove a check only when it
was the wrong thing to ask.

## Token budgets

If an agent does the work, you can say how many tokens you expect a task to take:

```console
tasqx add 'Port the payment adapter' --budget-tokens 200000
```

The budget counts new tokens: input, output and cache writes. Cache reads do not
count. `tasqx show` prints the budget and what is used.

A budget does not stop the agent. A task that goes over it was probably too big, and
`tasqx report --outcomes` counts how often that happens.
[Token accounting](../guides/token-accounting.md) explains how tokens are measured.

## tasqx tag

Adds one or more tags, to one task or several.

```console
tasqx tag 42 api release
tasqx tag 42 43 urgent
```

To tag the tasks of a filter or a range, use `tasqx modify project:web --tag urgent`.

A number is a task here. A tag of only digits needs its plus: `tasqx tag 42 +2026`.

The `+` is optional here. Adding a tag the task already has changes nothing.

A tag is stored in lower case, so `+API` and `+api` are the same tag. It cannot
contain a space: write `needs-paint`.

## tasqx untag

Removes one or more tags, from one task or several.

```console
tasqx untag 42 api
```

If the task does not have one of the tags you name, nothing is removed. The command
then lists the tags the task does have.

## tasqx annotate

Adds a note to a task, with the time.

```console
tasqx annotate 42 Called the plumber, waiting on a quote
```

The text is stored exactly as you typed it. `tasqx show 42` prints it, and
[`tasqx memory search`](Memory.md#tasqx-memory-search) finds it.

**A longer note.** Send a file:

```console
tasqx annotate 42 - < decision.md
```

Or type only `tasqx annotate 42`. Your editor opens (`$VISUAL`, then `$EDITOR`, then
`vi`). An empty file stores nothing.

**Correct a note.** `tasqx show` puts a number before each note. Name that number:

```console
tasqx annotate 42 --edit 2 Plumber quoted 400, booked for Friday
```

The note keeps its place and its time. Leave the text out to change it in your
editor.

**Move a note** to another task:

```console
tasqx annotate 42 --move 2 --to 57
```

`tasqx undo` takes back an edit or a move.

You can also name a note by its full id, or by the first eight or more characters of
it. If two notes start with the same characters, the command lists them and exits
with 5.

## tasqx unannotate

Removes the text of a note for good.

```console
tasqx unannotate 42 2
```

Use it for a password or a name that should not be there. The text is gone from your
task file, from the history and from later exports. `tasqx undo` cannot bring it
back.

`tasqx show` still says that a note was removed, and when.
