# First tasks

Create a project, add a few tasks, see how they are ranked, and finish one. Every
block below shows what the command prints.

## Sixty seconds with tasqx

Create a project, capture some work, and look at it.

```console
$ tasqx init work.tasqx --desc "The tasqx project itself"
work.tasqx
created   now your default project
```

Now capture a task. Everything after `add` is the title — except the bits tasqx
recognises as structure. That is the *inline sugar*: `+tag`, `project:`,
`!priority`, `due:`, `est:`, `repeat:`, `remind:`. Whatever is left over is the
title.

```console
$ tasqx add "Ship the v1 JSON API freeze +api +release project:work.tasqx !high due:friday est:4h"
▌ #1  Ship the v1 JSON API freeze
▌ added   H ▄▄▄▄ 15.7   work.tasqx   due Fri   +api +release   est 4h
```

The sugar was consumed; only the real title remains. Tags and a due date, no
project — `init` made `work.tasqx` the default, so it is filled in for you:

```console
$ tasqx add "Write the user guide +docs due:friday"
▌ #2  Write the user guide
▌ added   - ▄▄▄▁ 9.7   work.tasqx   due Fri   +docs
```

Every field is also available as a flag, which is what you want when a value
contains spaces or comes from a variable:

```console
$ tasqx add "Renew the TLS cert" project:work.tasqx +ops --due -1d
▌ #3  Renew the TLS cert
▌ added   - ▄▄▄▄ 12.0   work.tasqx   due yesterday   +ops
```

> **Careful** Flags go *outside* the quoted title.
> `tasqx add "Renew the cert --due -1d"` puts the text `--due -1d` in your
> title, because the shell hands tasqx one argument. Quote the title, leave the
> flags bare.

## Look at the working set

`tasqx list` shows the `@working` filter: everything pending or active that is
not blocked, hottest first. A bare `tasqx` prints the same table wherever it is
not talking to a person — piped, redirected, or under `--json` — and opens the
[dashboard](Dashboard-and-Live-View.md) when it is.

```console
$ tasqx list
@working   3 tasks · 1 overdue

  ID          URG  TASK                         PROJECT     DUE        TAGS
   1  H ▄▄▄▄ 15.7  Ship the v1 JSON API freeze  work.tasqx  Fri        +api +release
   3  - ▄▄▄▄ 12.0  Renew the TLS cert           work.tasqx  yesterday  +ops
   2  - ▄▄▄▁  9.7  Write the user guide         work.tasqx  Fri        +docs
```

The line above the table says which filter answered and what the answer holds
beyond its own size — how much of it is late, due before the day is out,
running, or blocked. In the `DUE` cells a deadline inside the coming week is named by its weekday,
one further out by its date, and today and tomorrow carry a clock when the
store holds one.

That `URG` column is urgency — a computed score, not something you set. The
letter in front of it is the priority you did set. `tasqx next` is the "what
now" button: the single hottest unblocked task.

```console
$ tasqx next
next    #1  Ship the v1 JSON API freeze
        H ▄▄▄▄ 15.7   work.tasqx   due Fri   +api +release
        tasqx start 1  ·  tasqx why 1
```

And `tasqx why` shows its arithmetic, so the ranking is never a mystery:

```console
$ tasqx why 1
#1  Ship the v1 JSON API freeze

  priority   H                 6.0
  deadline   due Fri           9.7
  age        created today     0.0
  urgency                     15.7
```

## Work it, finish it

```console
$ tasqx start 1
$ tasqx stop 1
$ tasqx done 1
▌ #1  Ship the v1 JSON API freeze
▶ started   H ▄▄▄▄ 15.7   work.tasqx   due Fri   +api +release   est 4h
▌ #1  Ship the v1 JSON API freeze
▌ stopped   H ▄▄▄▄ 15.7   work.tasqx   due Fri   +api +release   est 4h
▌ #1  Ship the v1 JSON API freeze
▌ done today   work.tasqx   due Fri   +api +release   est 4h
```

## The whole loop is four commands

- `tasqx init work`: create a project — just a name, no folder
- `tasqx add Buy milk`: capture a task (lands in the default project)
- `tasqx next`: the one thing to do now
- `tasqx done 1`: complete it

```console
tasqx init work
tasqx add Buy milk
tasqx next
tasqx done 1
```

That's a working task manager. Everything else on this wiki is optional depth.

A few things worth knowing on day one:

- **A project is just a name.** `init` creates no folder and touches nothing on
  disk except the task store. The first project you create becomes the default,
  so bare `tasqx add` knows where to file things.
- **Every task gets a short id** (`#1`, `#42`). That id is how you refer to it
  in every other command: `tasqx done 42`, `tasqx show 42`.
- **Capture takes shortcuts inline.** `tasqx add Ship it due:friday +api !high`
  sets a due date, a tag and a priority in one line. See
  [Adding and Editing Tasks](Adding-and-Editing-Tasks.md).
- **A bare `tasqx` in a terminal opens the dashboard** — a full-screen overview.
  In a script or pipe it prints the task table instead. See
  [Dashboard and Live View](Dashboard-and-Live-View.md).

## Getting help

tasqx ships its own documentation — no internet needed.

### tasqx manual

*Alias: `man`*

The complete guide, in your terminal. `tasqx manual` shows the table of
contents; `tasqx manual <command>` or `tasqx manual <topic>` opens one section.
`projects` and `daemon` are both a command and a topic, and open both pages.

| Command | What it does |
|---|---|
| `tasqx manual` | Table of contents |
| `tasqx manual add` | Everything about `add` |
| `tasqx manual filters` | The filter language |

### tasqx docs

The same guide as one self-contained HTML page, opened in your browser. No
external requests, nothing tracked — it's generated from the binary itself.

| Command | What it does |
|---|---|
| `tasqx docs` | Open in the browser |
| `tasqx docs --out guide.html` | Write the file instead |

### tasqx about

Who made tasqx, where to find it, and what build you are on. Five labelled
rows: the author, his LinkedIn, the project on GitHub, the build this binary
was made from, and the store it would open. It opens no store and no network —
the store line is the path a command *would* use, resolved without creating
anything.

```console
tasqx about
```

The build line is the same string `tasqx --version` prints: the crate version
plus the commit it was built from, or `unknown` for a build from a source
tarball, which has no git to ask. Quote it when you report a bug.

`tasqx about --notices` prints the third-party notices: the attribution and
licence texts of the embedding model built into the binary for memory search.

### Per-command help

Every command answers `-h` with usage, flags and copy-pasteable examples:

```console
tasqx add -h
```
