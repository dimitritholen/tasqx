# Examples

Three ways to use tasqx: build a feature, keep a personal list, and look back at a week.

## Build a feature

Make one project for the feature, and let the tasks wait for each other.

### Set up the feature

A dot in the name puts one project inside another:

```console
tasqx init myapp
tasqx init myapp.checkout
```

Add the tasks:

```console
tasqx add 'Design the checkout data model project:myapp.checkout !high est:4h'
tasqx add 'Build the order endpoint project:myapp.checkout !high est:6h'
tasqx add 'Connect the payment provider project:myapp.checkout est:8h'
```

Then say what waits for what. Here task 2 waits for 1, and task 3 waits for 2:

```console
tasqx dep 2 1
tasqx dep 3 2
```

A task that waits is not in your list until its turn comes.

### Put the context on the task

Write a note on the task for things you need to remember:

```console
tasqx annotate 2 "Prices are computed on the server. The price from the browser is only a hint."
```

Write a check for each thing that must be true at the end:

```console
tasqx check add 2 "POST /api/orders answers 201 and the order number"
```

`tasqx show 2` prints both.

### Work it, one task at a time

```console
tasqx next
tasqx start 1
tasqx done 1
```

`next` shows what to do now. `done` says which task can start:

```text
#1  Design the checkout data model
done today   tracked 3h 10m of 4h   myapp.checkout
  #2  unblocked - Build the order endpoint
```

To see the whole feature, and to add up its time:

```console
tasqx list project:myapp.checkout
tasqx report project:myapp.checkout
```

Do you work with pull requests? Then a pull request can
[start and finish its task](../wiki/Working-on-Tasks.md#tasqx-git).

### Where this stops

tasqx is for one person. You can share your tasks between your own computers and
agents, but you cannot give a task to a colleague.

## Keep a personal list

Write everything down, and look only at what you can do now.

### Capture without friction

```console
tasqx add "Buy milk"
tasqx add 'Renew passport due:friday !high +errands'
tasqx add 'Water the plants due:today repeat:"every 3 days"'
tasqx add "Call the dentist due:tomorrow remind:-1h"
```

If you do not know yet whether it is a task, make a [note](../wiki/Notes.md):

```console
tasqx note "Read the article about composting"
```

### Look only at what matters

```console
tasqx list
```

The most urgent task is at the top. `tasqx why 2` explains why a task is where it is.

Some things cannot start yet. Say when, and they stay out of your list until then:

```console
tasqx add 'Book the campsite wait:"in 3 weeks"'
```

### Defer, don't delete

| Command | What it does |
|---|---|
| `tasqx modify 4 due:monday` | Moves the due date. The reminder moves too |
| `tasqx cancel 4` | Takes the task out of your list |
| `tasqx reopen 4` | Brings it back |

### The five-minute weekly review

| Command | What it shows |
|---|---|
| `tasqx list "status:done completed.after:-7d"` | What you finished |
| `tasqx agenda` | What comes up |
| `tasqx chart heatmap` | On which days you finished tasks |

## Report on a week

These commands only read. They change nothing.

### The morning standup

```console
tasqx list "status:done completed.after:yesterday"
tasqx list status:active
tasqx list +blocked
```

This shows what is finished since yesterday, what is running, and what waits for
another task.

### The weekly view

| Command | What it shows |
|---|---|
| `tasqx report` | For each project: tasks, estimates, overdue, time and tokens |
| `tasqx report status` | The same, for each status |
| `tasqx chart throughput` | Tasks added and finished, week by week |
| `tasqx chart burndown` | How many tasks were open on each day |

### A report you can send someone

```console
tasqx report --html --out review.html
```

This makes one file that opens in any browser. It shows what changed in the last seven
days, what is running, what is blocked, and what comes next. For another period, use
`--since` and `--until`.

The notes on your tasks are not in the file. Add `--with-notes` to put them in.

### Is your estimate right?

If you use `tasqx start` and `tasqx stop`, the report shows the time you spent next to
your estimate.

### The retrospective the numbers can carry

```console
tasqx report --outcomes project --since -30d
```

This shows how the work went: which tasks were opened again, how good your estimates
were, and how many tasks were finished without a note.
[Reports and charts](../wiki/Reports-and-Charts.md#tasqx-report) explains each column.

A number like `1/3` means one of three tasks. With so few tasks it does not say much.
