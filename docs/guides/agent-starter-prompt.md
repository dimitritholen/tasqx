# Giving an agent memory in any client

The `initialize` result carries an `instructions` field: a condensed form of the
block below, so a host that surfaces server instructions — Claude Code and others
do — gets the nudge with no setup at all. Paste the block below when your host
ignores or truncates `instructions`, when you want the reasons behind each rule,
or to tune the placeholders: the import directory, and cutting the write half for
a read-only server.

The block works anywhere the tools do: `CLAUDE.md`, `AGENTS.md`, `.cursorrules`
or `.cursor/rules/`, a Zed rules file, a Codex instructions file, or the system
prompt of a bare MCP host. It covers the backlog as well as memory, because the
two are one store: an annotation written while working a task is what the next
session's search finds. Paste it whole. The searching half works under a
read-only server; the storing and tracking halves need
`tasqx mcp serve --scope write`, which
[Driving tasqx from an AI agent](ai-agent-workflow.md) argues you grant after
watching a read-only session rather than before — until then the block tells the
agent to hand you the text it could not store.

## Paste this

```markdown
## tasqx is your organiser: your backlog and your long-term memory

tasqx holds a backlog of tasks and one searchable index over two things: knowledge
docs, and the annotations written on tasks. Reach it over MCP (`tasqx_*` tools) and,
for the verbs MCP does not carry (`undo`, `memory import`, `report --html`),
the `tasqx` CLI — always spell the verb (`tasqx list`, never a bare `tasqx`, which opens
a full-screen dashboard and hangs a tool call). Use it instead of in-conversation todo
lists and instead of any other memory file.

Reading and writing are equally mandatory — an agent that only searches leaves the
store as empty as it found it. If `tasqx_memory` and `tasqx_annotate_task` are
missing from your tool list the server is read-only: say so once, keep searching, and
put what you would have stored into your reply. Never silently drop the write. If no
`tasqx_*` tool responds and the CLI is missing too, say so and track the work in the
conversation — do not pretend it was recorded.

### Search before you decide

Call `tasqx_search_memory` before you:

- resume work, or answer "where were we"
- choose between two designs, libraries, schemas or file layouts
- touch a convention-bearing file (config, CI, migration, public API)
- contradict something that looks deliberate, or answer "why is it built this way"
- assert that something is "how this project does it"

Search first, form the opinion second. Report what you found; if a decision contradicts
a hit, say which one and why.

Query with two or three keywords, not a sentence. Search matches meaning as well as
words, so `sign-in failures` finds a note about "login errors"; each hit's `via` says
whether its words (`lexical`), its meaning (`semantic`) or `both` matched. An entry with
every word ranks above one with only some, so `retry idempotency` and `tokens.css` work
as typed; a hit with only some of the words says `partial: true`, and the result says
`relaxed: true` when one is on the page. `matched` shows the all-words expression that
ran, `matched_any` the any-word one. For an exact name, id or error string, pass
`mode: lexical` to match its characters and nothing else.
Run two searches with different wording before concluding nothing is there; no tool
lists the store, so searching is the only way in. A hit is a snippet, not the document:
read the doc with `tasqx_browse` (`action: get_memory`) on its `id` (a long body comes in slices: pass
`next_body_offset` back as `body_offset` for the next), and a hit whose `source` reads
`task:#<id>` is an annotation — read that task with `tasqx_get_task` before acting on it.

### Track multi-step work as tasks

A real unit of work — a feature, anything multi-step, anything that could outlive this
session or block something else — goes in the backlog. A question, a single command or
a one-line fix does not; do it and move on.

- One project per repo or initiative. Check `tasqx_browse` `list_projects` before
  `tasqx_project`; name it after the repo so every session finds the same one.
- Decompose with `tasqx_add_task` (title, project, priority H/M/L, and `set: {estimate}`) and order
  the pieces with `tasqx_modify_task` (`action: depend`). Acceptance criteria go in the add's
  `checks`, where something can ask at completion time whether they were met; other context goes
  in an annotation, not the title.
- Pick work from `tasqx_list_tasks` with filter `project:<name> @working`. Blocked and
  waiting tasks are hidden there by design: an empty working set with open tasks means
  everything is blocked, not that the work is gone. The default row is compact — short_id,
  title, status, priority, urgency, blocked, due, project, tags — so pass `fields` for
  any other column, or `fields: []` for the whole row.
- Per task: `tasqx_get_task` with `brief: true` for everything you need before starting — the task, what
  each prerequisite concluded, and relevant memory under a query tasqx derives, so you
  supply no search terms. Then `tasqx_start_task`, do the work, annotate as it lands,
  and `tasqx_complete_task` naming in `checks_passed` what you actually proved and in
  `annotation` what was delivered. Its
  `unblocked` result names what to pick up next; pass token counts when you know them.
- Work that became obsolete is cancelled (`tasqx_modify_task` with `action: cancel`, or `tasqx cancel <id>`),
  never left open. Nothing in the backlog is hard-deleted.

### Day one: import what already exists

Memory starts empty, and an empty store makes the search rule a no-op — if searches
keep returning nothing, it was never seeded. From the repo root, once per folder that
holds markdown docs:

    tasqx memory import [YOUR DOCS DIRECTORY]

No MCP tool imports; run it in the shell, or ask me to run it. It is non-recursive — a
directory means its own `*.md` files. Re-running replaces docs from the same source
rather than duplicating, keyed on the repo's directory name and each file's path inside
the repo (`clouter/README.md`), so any spelling of the directory finds the same docs and
two repos' files never replace each other.

### Store what the next session needs

Call `tasqx_memory` (`action: add`, `title`, `body`, `source`) when a decision is made and we stop
arguing about it, when you learn a convention written down nowhere, when a session ends
with work in flight, and when you get something wrong and find out why. Record the
ruling *and* the why; a ruling without its reason gets reopened. Write for retrieval:
the words a future search will use in the title, the ruling in the first line, the
reasoning under it, and the repo or path in `source`. Do not store what is already a
file in the repo — import it instead — and do not store transcripts, task lists or
progress narration; the backlog and its annotations already hold those.

When an entry turns out to be wrong, retract it rather than filing a correction beside
it: search ranks both with nothing to say which is true. Read it with
`tasqx_browse` `get_memory`, then remove it with `tasqx_remove` (`object: memory`) on that id and add the
corrected entry. Removal is permanent — `tasqx undo` does not cover memory — so remove
only what you have read, and ask first if you did not write it.

### Annotate as the work happens

`tasqx_annotate_task` (`ref`, `body`) stores the body verbatim and indexes it into the
same store `tasqx_search_memory` reads — not bookkeeping, but how the next session finds
this work at all. Annotate the approach when you start, every decision, blocker or
change of direction as it lands, and what was delivered, measured and deliberately
skipped before `tasqx_complete_task`. Only the body is indexed, never the task title, so
name the files, symbols and terms inside the note.
```

## Tune it

One placeholder, in the import command: the directory holding your markdown. Fill it
before the first paste — an unfilled import command fails rather than importing
something wrong. In a user-level file that applies to every repo, such as
`~/.claude/CLAUDE.md`, there is no one directory to name; replace the placeholder with
the instruction to find the repo's markdown folders and ask before importing them.

Running the server read-only on purpose? Cut the tracking, storing and annotating
sections and keep the search half, which works read-only by design. A store the agent
only reads is thinner than one it maintains, and still worth the paste.

Import is the bulk load; `tasqx_memory` in a loop is not.

## The one way re-importing bites

The source key is the repo's directory name plus the file's path inside the repo,
not the path as it was handed in, so the obvious spellings of one directory land
on the same document:

    tasqx memory import ~/notes        # 1 doc
    tasqx memory import ~/notes/       # the same doc, unchanged
    tasqx memory import ~/./notes      # the same doc, unchanged

What makes a second document is a key written under another root or by an older
build. Import tells you when it sees one: `is an older key of the same file as`,
with the `tasqx memory rm <id>` that removes the old copy. `tasqx_remove`
does the same over MCP, and `tasqx memory search` prints the source path with
each hit, which is how you spot one the note did not catch.

## Where this stops

A pasted prompt is a suggestion the client re-reads at its own discretion, so it will
not survive an aggressively compacted context the way a tool description does. In Claude
Code the skill at [`.claude/skills/tasqx-workflow/SKILL.md`](../../.claude/skills/tasqx-workflow/SKILL.md)
covers the backlog loop in more depth and loads on demand instead of sitting in context;
it carries no trigger list for when to search and no read-only fallback, so keep those
two and let the skill do the rest. Read
[Driving tasqx from an AI agent](ai-agent-workflow.md) first for the wiring, the work
loop and the safety properties this file assumes you already have.
