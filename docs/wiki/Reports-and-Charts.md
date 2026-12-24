# Reports and charts

See what is finished, what is left, and how much time and how many tokens it took. You
can read it in the terminal, or make a web page to send to someone.

## tasqx report

Counts your tasks for each project:

<!-- fixture: report -->
```console
$ tasqx report
PROJECT  COUNT  EST  OVERDUE  TRACKED                TOKENS
api         10  16h        0     4h15   cacheR 7.0M ~medium
home         2    -        0        -                     -
infra       11  15h        1     5h10   cacheR 2.8M ~medium
mobile      16  18h        0     9h50   cacheR 7.7M ~medium
website     18  38h        0    36h25   cacheR 2.4M ~medium

TOTAL       57  87h        1    55h40  cacheR 20.1M ~medium

TOKENS shows the largest of four buckets (cacheR/cacheW/in/out) by volume;
--metrics tokens_in,tokens_out,tokens_cache_read,tokens_cache_creation or
--html shows all four.
```

| Command | What it does |
|---|---|
| `tasqx report` | One line for each project |
| `tasqx report status` | One line for each status |
| `tasqx report priority` | One line for each priority |
| `tasqx report project:work` | Only tasks that match a [filter](Finding-Tasks.md#the-filter-language) |
| `tasqx report --since -7d` | Only the time and tokens of the last 7 days |

EST is the estimate, and TRACKED is the time the clock ran.

TOKENS shows the largest of four numbers: read from cache (`cacheR`), written to cache
(`cacheW`), `in` or `out`. tasqx does not add them up, because they do not cost the
same. See all four with:

```console
tasqx report --metrics tokens_in,tokens_out,tokens_cache_read,tokens_cache_creation
```

[Token accounting](../guides/token-accounting.md) explains where the numbers come from.

### Grouping and what counts

Finished tasks count. Cancelled tasks do not. To count them too, add `--all`, or ask for
them:

```console
tasqx report --all
tasqx report status:cancelled
```

If you give both a group and a filter, the group comes first:
`tasqx report status project:work`.

### The HTML report

Makes one web page of a period:

```console
tasqx report --html --out review.html
```

The period is the last 7 days on your computer, today included. Choose another with `--since` and
`--until`:

```console
tasqx report --html --since 2026-09-01 --until 2026-10-01 --out september.html
```

A date in `--until` is not counted itself, so this report ends on 30 September. For a
report of today only, use `--since today`.

| Part of the page | What it shows |
|---|---|
| The top | Tasks done, added, blocked and late, compared with the period before |
| Standup | What was done yesterday, what is running, what is blocked, and the next five tasks |
| Projects | One line for each project. Click it to see only that project |
| Net flow | Tasks added and done for each 7 days |
| Outcomes | How the work went. See [below](#tasqx-report---outcomes) |
| Find a task | Search in every task of the report |

The page is one file and loads nothing from the internet. You can send it by mail. It
uses your [theme](Settings-and-Themes.md#tasqx-theme), or the one you name with
`--theme`.

The text of your notes is not in the page, because you may send it to someone.
`--with-notes` adds the last three notes of each task. `--all` adds cancelled tasks to
the search.

Without `--out`, the page goes to the terminal. The page is always grouped by project,
so `tasqx report status --html` is refused.

## tasqx report --outcomes

Shows how finished work went.

<!-- fixture: report-outcomes -->
```console
$ tasqx report --outcomes
PROJECT  CLOSED  DONE  REWORK  FORCED  SILENT     CALIB  DROPPED  OVER  UNPROVEN  UNBRIEFED               TOKENS
api           7     6     0/6     0/6     0/6  ×1.17 n3      1/7   1/2         -        6/6  cacheR 7.0M ~medium
```

| Column | What it counts |
|---|---|
| CLOSED | Tasks that were finished or cancelled |
| DONE | Tasks that were finished |
| REWORK | Finished tasks that were opened again |
| FORCED | Tasks finished with `--force` while they still waited for another task |
| SILENT | Finished tasks without a note |
| CALIB | Real time compared with the estimate. `×1.17 n3` means 1.17 times the estimate, over 3 tasks |
| DROPPED | Tasks that were started and then cancelled |
| OVER | Tasks that used more than their token budget |
| UNPROVEN | Finished tasks with a check that was open or failed |
| UNBRIEFED | Finished tasks whose brief nobody read |
| TOKENS | The same as in `tasqx report` |

`1/7` means one of seven. Look at the second number too. One of three tells you much
less than ten of thirty.

Only closed tasks count here. You can group and filter as before:

```console
tasqx report --outcomes project --since -30d
```

## tasqx chart

Draws a chart in the terminal.

### Tasks added and done

<!-- fixture: chart-throughput -->
```console
$ tasqx chart throughput
weekly throughput   4-wk velocity 3.0 done/wk · WIP trending up

  WEEK  ADD             DONE               NET
  W27     2 ▄▄▄            3 ▄▄▄▄           -1
  W28     5 ▄▄▄▄▄▄▄        2 ▄▄▄            +3
  W29     5 ▄▄▄▄▄▄▄        5 ▄▄▄▄▄▄▄         0
  W30     4 ▄▄▄▄▄▄         4 ▄▄▄▄▄▄          0
  W31     1 ▄              5 ▄▄▄▄▄▄▄        -4
  W32     4 ▄▄▄▄▄▄         2 ▄▄▄            +2
  W33     7 ▄▄▄▄▄▄▄▄▄▄     3 ▄▄▄▄           +4
  W34     5 ▄▄▄▄▄▄▄        1 ▄              +4
  W35     6 ▄▄▄▄▄▄▄▄▄      3 ▄▄▄▄           +3
  W36     5 ▄▄▄▄▄▄▄        4 ▄▄▄▄▄▄         +1
  W37     2 ▄▄▄            4 ▄▄▄▄▄▄         -2
  W38     2 ▄▄▄            1 ▄              +1  partial
```

Shows whether you finish as fast as you add. `tasqx chart` alone draws this one too.

### Work left

<!-- fixture: chart-burndown -->
```console
$ tasqx chart burndown
remaining open · all tasks   17 left · up 5 over 30 days

  18 ┤                                             ╭─────────╮        ╭────
     │               ╭──────────────────╮   ╭──────╯         ╰────────╯
     │ ───────╮    ╭─╯                  ╰───╯
     │    ····╰────╯····
     │                  ···············
     │                                 ··············
     │                                               ··············
   0 ┤                                                             ········
     └─────────────────────────────────────────────────────────────────────
     18 Aug                                                         16 Sep
```

The line is the number of open tasks. The dotted line goes straight from the first day
to zero, so you can compare.

A finished task that you imported without its history counts as open from the day it
was made to the day it was finished.

### Busy days

<!-- fixture: chart-heatmap -->
```console
$ tasqx chart heatmap
Completions · last 12 weeks   ░░ 0  ▒▒ 1–2  ▓▓ 3–4  ██ 5+
      Jun       Aug       Sep
  Mon ▒▒░░▒▒▒▒░░░░▒▒░░░░▒▒▒▒░░
      ░░░░▒▒░░▒▒▒▒░░░░░░▒▒▒▒▒▒
  Wed ▒▒░░▒▒▒▒▒▒▒▒▒▒░░▒▒▒▒▒▒░░
      ░░▒▒░░░░▒▒░░▒▒░░▒▒░░▒▒
  Fri ▒▒▒▒░░▒▒▒▒░░░░▒▒░░░░░░
      ░░░░▒▒░░▒▒░░░░░░▒▒░░░░
  Sun ░░░░▒▒░░░░░░░░░░░░░░░░
  ▸ 37 done · current streak 0 days · best 5
```

Each square is a day. The more tasks you finished, the stronger its colour.

### Options

| Chart | Option |
|---|---|
| `throughput` | `--weeks 20`. The default is 12 |
| `burndown` | `--days 90`. The default is 30 |
| `heatmap` | `--weeks 20`, or `--year`. The default is 12 weeks |

Every chart takes a filter:

```console
tasqx chart burndown project:work +urgent
```

## tasqx why

`tasqx why 42` shows how the urgency of one task was worked out. See
[Find tasks](Finding-Tasks.md#tasqx-why).
