# Examples

Three ways to use tasqx from start to finish: build a feature, keep a personal list,
and report on a week.

## Build a feature

The pattern: one sub-project per feature, tasks ordered by dependencies, context in
annotations. It replaces a board for solo work — the dependency graph does the sprint
grooming for you.

### Set up the feature

A feature is a sub-project under your product, named with a dot:

- `tasqx init myapp`: once, for the product
- `tasqx init myapp.checkout`: the feature

```console
tasqx init myapp
tasqx init myapp.checkout
```

Capture the work, then wire the order. A task with an unresolved dependency is
*blocked* and stays out of your working set until its turn comes:

- `tasqx dep 2 1`: #2 waits for #1
- `tasqx dep 3 2`: #3 waits for #2

```console
tasqx add "Design the checkout data model" project:myapp.checkout !high est:4h
tasqx add "Implement cart-to-order endpoint" project:myapp.checkout !high est:6h
tasqx add "Payment provider integration" project:myapp.checkout est:1d
tasqx dep 2 1
tasqx dep 3 2
```

### Put the context on the task

Annotations are stored verbatim — newlines, markdown, code blocks and all. This is
where acceptance criteria, links and implementation notes live:

```console
tasqx annotate 2 '## Acceptance criteria
- [ ] POST /api/orders returns 201 + order id
- [ ] Prices recomputed server-side; client prices are a hint, never truth
- [ ] Idempotency-key header prevents duplicate orders on retry

See ADR-012 for the locking decision.'
```

`tasqx show 2` prints it back, unmangled.

### Work it, one task at a time

- `tasqx next`: the single highest-urgency unblocked task
- `tasqx done 1`: prints `#2  unblocked - <title>` under the done line for each task it released

```console
tasqx next
tasqx start 1
tasqx done 1
```

If your pull requests follow the `task/<id>-<slug>` branch naming, `tasqx git event`,
called from a CI step, a hook or a script, can start and complete the task when
the PR opens and merges (a merge completes it only when every check passed and
nothing blocks it); see
[Working on Tasks](../wiki/Working-on-Tasks.md#tasqx-git). Moving to another
machine? See [Syncing Between Machines](../wiki/Syncing-Between-Machines.md).

`done` announces what its completion released — you never have to work out what is
next by hand. `tasqx list project:myapp.checkout` shows the whole feature;
`tasqx report project:myapp.checkout` totals the feature's estimates — done work
included, since a plain report skips only cancelled tasks. Name a status when
you want less: `tasqx report "project:myapp.checkout status:pending"` totals
what you have not started yet.

### Where this stops

tasqx is single-user and local. There are no sprints, and `tasqx claim` keeps agents off the same task but
assigns nothing to a person. The moment a second person needs to work the same
backlog, you have outgrown this pattern.

## Keep a personal list

The capture-everything, trust-the-list workflow. The design goal: adding a task is
one line with no ceremony, and the list you look at shows only what is actionable
now.

### Capture without friction

Everything after `add` is the title, except the parts tasqx recognises as structure:

```console
tasqx add Buy milk
tasqx add "Renew passport due:friday !high +errands"
tasqx add "Water the plants" repeat:"every 3 days"
tasqx add "Call the dentist due:tomorrow remind:-1h"
```

Dates take natural language — `tomorrow`, `friday 17:00`, `in 3 days`, `eom` — and
reminders anchor to the due date, so when the due date moves, the reminder moves
with it.

Not sure it is a task yet? `tasqx note "read the RFC about retries"` captures it
outside your list, and `tasqx notes` shows them later; see
[Notes](../wiki/Notes.md).

### Look only at what matters

`tasqx list` is the working set: pending and active tasks that are not blocked,
hottest first. (A bare `tasqx` opens the dashboard on a terminal, and prints this
same table everywhere else — in a pipe, a redirect, or under `--json`.) Urgency is computed from priority, due proximity and age — and
`tasqx why 42` shows the arithmetic, so the ordering is never a mystery.

Things you cannot act on yet stay out of sight until they become actionable:

| Command | What it does |
|---|---|
| `tasqx add "Book the campsite wait:2026-08-01"` | Backlog until August 1 |
| `tasqx add "Prep the demo scheduled:monday"` | Surfaces on Monday |

### Defer, don't delete

| Command | What it does |
|---|---|
| `tasqx modify 42 due:monday` | Push it out, reminder moves along |
| `tasqx cancel 17` | Reversible, kept in history |
| `tasqx reopen 17` | Changed your mind |

`cancel` is not delete: the task stays in the event log and out of your reports'
way. There is no destructive path in daily use.

### The five-minute weekly review

| Command | What it does |
|---|---|
| `tasqx list "status:done completed.after:-7d"` | What got finished |
| `tasqx report status` | Open vs done; cancelled stays out |
| `tasqx chart heatmap` | Completion density, calendar-style |

## Report on a week

Everything below is a pure read of the same API the CLI uses — reports never mutate.

### The morning standup

What you finished, what is in flight, what is stuck:

- `tasqx list "status:done completed.after:yesterday"`: yesterday's output
- `tasqx list`: today's working set

```console
tasqx list "status:done completed.after:yesterday"
tasqx list
tasqx list "status:pending" --json | jq '[.tasks[] | select(.blocked)]'
```

### The weekly view

| Command | What it does |
|---|---|
| `tasqx report` | Per-project: count, estimates, overdue, tracked, tokens |
| `tasqx report status` | The same, grouped by lifecycle state |
| `tasqx chart throughput` | Added vs done per ISO week |
| `tasqx chart heatmap` | Completion density, calendar-style |
| `tasqx chart burndown` | Remaining open tasks over the last N days |

Charts render natively in the terminal from the event log — every add, done and
cancel was recorded transactionally, so the history is complete by construction,
not sampled.

### A report you can send someone

```console
tasqx report --html --out review.html
```

One self-contained file: inline CSS and SVG, no external requests, both light and
dark schemes. Open it in a browser, attach it to a mail, drop it in a channel.
Seven built-in themes (`--theme slate`, `slate-light`, `nord`, `gruvbox`, `dracula`,
`solarized`, `mono`).
It opens with what changed in the last 7 days against the 7 before, then a
standup — done yesterday, in progress, blocked and by what, the next five — so
it doubles as the notes for the meeting. `--since`/`--until` pick another
period. Annotation bodies stay out of the file unless you add `--with-notes`.

### Time tracking honesty

`tasqx start`/`stop` accumulate tracked time per task, and reports show tracked
against estimate per project — which is how you find out your "4h" tasks are 9h
tasks before you promise the next deadline.

### The retrospective the numbers can carry

`tasqx report` says what the work cost. `--outcomes` says how it went:

```console
tasqx report --outcomes project --since -30d
```

REWORK counts completions that were later reopened. SILENT counts completions
nobody annotated — the ones that taught the next session nothing. CALIB is the
median tracked-over-estimate ratio, which is the "4h tasks are 9h tasks"
sentence above as a number. DROPPED is work that was started and then
cancelled. FORCED counts completions that overrode an open blocker with
`--force`. OVER counts completions that went past their token budget, UNPROVEN
those that closed with an acceptance check still open or failed, and UNBRIEFED
those whose task has no recorded `tasqx brief` (or memory-carrying
`tasqx_start_task`); each is read against the completions that could have been
one. [Reports and Charts](../wiki/Reports-and-Charts.md#tasqx-report)
has the full column table.

Every rate reads `count/n`, never a percentage, and the reason is worth a
sentence at a standup: 3/12 and 3/3 are the same percentage and very different
news. Check the denominator before you act on the number — a rework rate over
three completions is not evidence of anything.
