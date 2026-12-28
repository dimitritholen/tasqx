# Dates, reminders and recurrence

Write a date the way you say it: `friday`, `tomorrow 17:00`, `in 3 days`. This page
lists what tasqx understands, and how to get a reminder or a task that comes back.

## Writing a date

You can write a date in the title (`due:friday`) or as an option (`--due friday`). The
same words work for `due`, `scheduled`, `wait` and `remind`, and in
[filters](Finding-Tasks.md#the-filter-language). Put quotes around a date with a space:
`due:"friday 17:00"`.

### What you can write

| Kind | Examples |
|---|---|
| A day | `today`, `tomorrow`, `yesterday`, `2026-07-20` |
| A weekday | `friday` or `fri`: the first one after today. `next friday`: the one in the week after this one. In `completed.` filters and `--since`, `friday` is the last one before today |
| A week or month | `next week`: Monday of next week. `eow` or `end of week`: Sunday. `eom` or `end of month` |
| From today | `in 3 days`, `in 2 weeks`, `in 1 month`, `in 1 year` |
| The same, short | `3d`, `2w`, `1mo`, `1y`. `-1d` is yesterday |
| A time | `17:00`, `5pm`: the next time it is 17:00 |
| A day and a time | `friday 9am`, `tomorrow 17:00`, `2026-07-20T17:00` |
| This moment | `now` |

`at`, `on` and `by` are ignored, so `by friday 17:00` works too.

tasqx refuses `this friday`, `last friday`, `next month`, `noon` and `in 2 hours`. It
does not guess. The error shows dates that work:

```console
$ tasqx add "Overdue ping" --due -2h
error [bad_request]: could not parse date: "-2h" (try e.g. tomorrow, friday, 2026-07-20, "in 3 days" (day/week/month/year offsets only, no hours/minutes), eom, or 2026-07-20T17:00)
```

### Days and times are your own

`today` is the day on your computer, and so are `tomorrow`, the weekdays and the days
in a filter. `due:17:00` is 17:00 on your computer, and tasqx shows it as 17:00 there.
`tomorrow 09:00` is nine in the morning, tomorrow.

`tasqx about` says which time zone your computer is in. It is UTC on many servers. Set
`TZ` for another one, for example `TZ=Europe/Amsterdam`. If you change the time zone of
your computer, tasqx follows. A running daemon does so within five minutes.

You can also write the time zone behind the time. This is 17:00 in summer in Amsterdam,
wherever you type it:

```console
tasqx add "Call the bank" --due 2026-07-20T17:00:00+02:00
```

`Z` behind a time means UTC. `--json` and `tasqx export` always write times in UTC, with
that `Z`.

When the clock goes forward, an hour does not exist. A time in that hour is taken as long
after the change: 02:30 becomes 03:30. When the clock goes back, an hour comes twice, and
a time in it is the first one.

A date without a time means the whole day. The task is late when that day is over on
your computer. If you sync with a computer in another time zone, the date is the same
there, and the task is late when the day is over there. A date with a time is the same
moment on both, and each shows it on its own clock.

## The four date fields

| Field | Use it for | What it does |
|---|---|---|
| `due` | The day it must be finished | The task becomes more urgent as the day comes closer |
| `scheduled` | The day you want to start | The task is out of the working set until then |
| `wait` | The day you want to see it again | The same, but the [agenda](Finding-Tasks.md#tasqx-agenda) does not use this date |
| `remind` | When you want a message | See [Reminders](#reminders) |

```console
tasqx add "Book the campsite" --wait 2026-08-01
tasqx add "Prepare the demo" --scheduled monday --due "friday 9am"
```

### Estimates

`est:` is how long you think a task takes: `90m`, `4h`, `1h30m`, `2d` or `1w`.
[`tasqx report`](Reports-and-Charts.md#tasqx-report) adds them up.

## Reminders

A task has a reminder only if you ask for one:

| Write | You get a message |
|---|---|
| `remind:-1h` | One hour before the due time |
| `remind:-2d` | Two days before |
| `remind:"friday 9am"` | At that moment |
| `remind:friday` | When Friday begins on your computer |

```console
tasqx add "Call the bank" --due "friday 9am" --remind -30m
```

A `-` means before the due time and a `+` means after it, for example `+15m`. The
units are `s`, `m`, `h`, `d` and `w`, one number and one unit. A reminder with a sign
follows the due date: if you move the due date, the reminder moves too. It needs a due date, and is refused
without one.

### Who delivers them

The [daemon](The-Daemon.md#running-it) does. Without a running `tasqx daemon` you get
no reminders.

The daemon prints one line in the terminal where it runs:

```text
tasqx reminder: [#1] Call the bank (due Fri 18 Sep 09:00)
```

That line is all. tasqx shows no pop-up on your desktop.

### It fires exactly once

If the daemon was not running at the time of a reminder, you get it when the daemon
starts again. You do not get the same reminder twice. If you move the due date, the
reminder has a new time, so you get a new message.

### Firing one by hand

A script can send a reminder through the [JSON API](../site/api.md) with
`reminder.fire`. The answer has `"fired":false` when that reminder was already sent.

```console
echo '{"tasqx":"1","method":"reminder.fire","params":{"ref":"1","at":"2026-09-18T08:30:00Z"}}' | tasqx api
```

## Recurrence

`repeat:` makes a task come back. When you finish it, tasqx makes the next one with a
new date.

| Write | It comes back |
|---|---|
| `daily`, `weekly`, `monthly` | Every day, week or month |
| `every 3 days`, `every 2 weeks`, `every 1 month` | After that many days, weeks or months |
| `every monday` or `weekly on mon` | Every Monday |
| `every mon,wed,fri` or `weekly on mon,wed,fri` | On these days |
| `monthly on day 15` | On the 15th |
| `monthly on the 2nd tuesday`, `monthly on the last friday` | On that weekday of the month |

```console
tasqx add "Water the plants" --due today --repeat "every 3 days"
tasqx add "Standup" --due monday --repeat "weekly on mon,wed,fri"
tasqx add "Pay the rent" --due 2026-09-01 --repeat "monthly on day 1"
```

A task that is due at 09:00 comes back at 09:00, also after the clock has changed for
summer or winter.

tasqx keeps one form of each rule: write `every monday`, and it shows `weekly on mon`.

Anything else is refused, such as `yearly` or `monthly on 15`. The error lists the
rules.

`tasqx done` shows the next task it made:

<!-- fixture: first-repeat -->
```console
$ tasqx done 1
▌ #1  Water the plants
▌ done today   work   due today
  #2  next, due Sat
```

The new task gets the first note of the old one, and its checks, all open again. A note
that an agent writes in the call that completes the task stays on the old one.
`tasqx brief` on the new task shows how the last one ended.

Stop it like this:

```console
tasqx modify 42 --clear recurrence
```

### Missed occurrences collapse

If you do not finish a daily task for a week, you still have one task and not seven.
When you finish it, the next one gets the first date after now.

### Month-end, precisely

Not every month has a day 31. Two rules treat that differently:

| Rule | From January 31 it goes to |
|---|---|
| `monthly on day 31` | February 28, then March 31 |
| `every 1 month` | February 28, then March 28 |

Use `monthly on day 31` for the last day of each month.
