# The filter grammar

One small grammar, used everywhere a query is taken: `list`, `report`, `export`,
`watch`, `task.list`, and the MCP tools. Learn it once.

## The grammar

<!-- generated: filter-grammar -->

## Predicates

| Predicate | Matches |
|---|---|
| `+api` | Tasks tagged `api`. |
| `-api` | Tasks *not* tagged `api`. |
| `project:work.tasqx` | Exact project match. |
| `proj:work` | The same as `project:`. |
| `priority:high` | Exact priority: `H`, `M`, `L`, or `high`, `medium`, `low`. |
| `status:pending` | Exact status: `triage`, `backlog`, `pending`, `active`, `done`, `cancelled`. `backlog` is the date-held backlog; a proposal in `triage` is never in it. |
| `status:any` | Every status, `done` and `cancelled` included; also spelled `status:all`. Overrides a default that hides closed tasks. |
| `weekly review` | Free text: a bare word is a case-insensitive substring of the title, and several words must all appear. Quote a phrase to match it as one — `"memory explorer"`. `title:review` and `title:"weekly planning"` are the explicit spelling; `%` and `_` are ordinary characters. |
| `@working` | Status pending or active, *and* not blocked. The default filter. |
| `@blocked` | Open, with at least one dependency that is not yet done or cancelled. Also spelled `+blocked` or `status:blocked`. |
| `due.before:<date>` | Due strictly before that instant. Takes any date `due:` takes — `tomorrow`, `friday`, `2026-07-25`, `eom`, `"in 3 days"`, or a full RFC3339 instant. |
| `due.after:<date>` | Due strictly after that instant. Same date grammar. |
| `due.is:<date>` | Due on the UTC day that date names: `due.is:today`, `due.is:2026-07-25`. Same date grammar. |
| `completed.before:<date>` | Finished strictly before that instant. Same date grammar; pair with `status:done`. |
| `completed.after:<date>` | Finished strictly after that instant. Same date grammar. |
| `completed.is:<date>` | Finished on the UTC day that date names. Same date grammar. |
| `@overdue` | Open and past its deadline. A deadline without a time is late once its day has ended. A task in `triage` is never overdue. |
| `@today` | Open and due today (the UTC day), overdue or not. A task in `triage` is left out. |
| `@claimed` | Under a live claim, whoever holds it. |

## Values with spaces

A space separates predicates, so a project whose name contains one must be
double-quoted: `project:"Home Renovation"`. A tag never contains one — tags are
stored lowercased and a spaced tag is refused, so `+API` matches `api`.

- Inside quotes, spaces and parentheses are ordinary characters and `and`/`or`
  are ordinary words, so a project named `a (b)` does not break the grouping.
- Write `\"` for a literal quote and `\\` for a literal backslash.
- Quoting changes where a predicate *ends*, not what it means: `"project:x"` is
  still a project match.
- The quotes must reach tasqx, so protect them from your shell:
  `'project:"Home Renovation"'`.

`tasqx add` and `tasqx modify` split their inline sugar with the same scanner,
but the two sides differ on purpose. The write side also honours the argument
boundary your shell drew, so `tasqx add "paint" project:Home Renovation` files
the task. The read side refuses the same words: `project:Home Renovation` could
equally be a project match plus a stray token, and guessing would answer with
the wrong rows at exit 0. A refused read costs a retype; a wrong one cannot be
noticed. The quoted spelling works on both sides, so learn that one. A name
containing a quote needs the escaped form on both sides:
`project:"My \"Big\" Project"`.

```console
tasqx list project:"Home Renovation" +paint
```

## Combining

A space is an implicit `and`. `or` and parentheses are explicit, and both
keywords are case-insensitive.

```console
$ tasqx list "(+api or +ops) and status:pending"
(+api or +ops) and status:pending   2 tasks · 1 overdue

  ID          URG  TASK                         PROJECT     DUE        TAGS
   1  H ▄▄▄▄ 15.7  Ship the v1 JSON API freeze  work.tasqx  Fri        +api +release
   3  - ▄▄▄▄ 12.0  Renew the TLS cert           work.tasqx  yesterday  +ops
```

## Saved filters

Name a filter you type often in the `[filters]` table of `config.toml`
(`tasqx config path` prints where it is):

```toml
[filters]
mine = "+me or +team"
urgent = "@overdue or priority:H"
```

Then `@mine` works anywhere the command line takes a filter:
`tasqx list @mine and project:work`. The CLI puts the saved text in parentheses
before it sends the filter, so its `or` stays inside it. `tasqx config list`
shows each one as `filters.<name>`; edit them in the file, because
`tasqx config set` refuses them.

- A saved filter cannot use another saved filter; the command is refused and
  names both.
- A name a built-in already has (`working`, `blocked`, `overdue`, `today`,
  `claimed`) is ignored with a warning, and the built-in wins.
- Saved filters belong to the command line. `task.list` and the MCP tools take
  the built-ins only and refuse any other `@name`.

## Two behaviours worth knowing

**Dates compare as instants, not strings.** `due.before:` and `due.after:` parse
both sides to timestamps and compare those. `2026-07-17T00:00:00Z` and
`2026-07-17T02:00:00+02:00` are the same instant, and the filter knows it — a
lexicographic comparison would not. A relative bound resolves once, when the
filter is parsed, so every row in one query is compared against the same
`tomorrow`. A date the parser cannot read is refused by name rather than quietly
matching nothing.

> **Careful** **Unknown tokens are rejected.** A token the grammar does not
> recognise is an error naming the token, not a term that matches everything.
> So `tasqx list "colour:red"` fails — `colour:` is not a predicate —
> instead of silently listing every task. The same goes for a dangling `or` or
> an unclosed `(`. Values follow the same rule when the set of them is
> *closed*: `status:` and a date bound have a fixed list of accepted values,
> so `status:pendign` is an error naming the value and the six statuses, not
> an empty table. A `project:` or a tag is different on purpose — those names
> are made at runtime, so an unknown one simply matches no row.

## Where the grammar stops

On purpose, and permanently: no arithmetic, no computed expressions, no
subqueries. A filter language that grows those becomes a query language nobody
can predict. For anything beyond this, [export](Import-and-Export.md) to JSON and use a real
tool — `jq`, a script, whatever you like. The store is yours.
