# Starter prompt

Text to paste into the instructions of your agent, so that it uses tasqx for its tasks
and its memory.

Claude Code, Codex and Gemini do not need it: [`tasqx setup`](../wiki/Connect-Your-Agent.md#tasqx-setup)
gives them a skill with the same rules. Use it for another tool, or when you want to
change the rules.

[Connect the agent](../wiki/Connect-Your-Agent.md#connect-a-tool-by-hand) first.

## Where to paste it

- `CLAUDE.md` for Claude Code
- `AGENTS.md` for Codex and many other tools
- `.cursor/rules/` for Cursor
- the system prompt, if your tool has no such file

## Paste this

```markdown
## tasqx is your organiser: your backlog and your long-term memory

tasqx holds a backlog of tasks and one searchable index over two things:
knowledge docs, and the annotations written on tasks. Reach it over MCP
(`tasqx_*` tools) and, for the verbs MCP does not carry (`undo`,
`memory import`, `report --html`), the `tasqx` CLI — always spell the
verb (`tasqx list`, never a bare `tasqx`, which opens a full-screen
dashboard and hangs a tool call). Use it instead of in-conversation todo
lists and instead of any other memory file.

Reading and writing are equally mandatory — an agent that only searches
leaves the store as empty as it found it. If `tasqx_memory` and
`tasqx_annotate_task` are missing from your tool list the server is
read-only: say so once, keep searching, and put what you would have
stored into your reply. Never silently drop the write. If no `tasqx_*`
tool responds and the CLI is missing too, say so and track the work in
the conversation — do not pretend it was recorded.

### Search before you decide

Call `tasqx_search_memory` before you:

- resume work, or answer "where were we"
- choose between two designs, libraries, schemas or file layouts
- touch a convention-bearing file (config, CI, migration, public API)
- contradict something that looks deliberate, or answer "why is it built
  this way"
- assert that something is "how this project does it"

Search first, form the opinion second. Report what you found; if a
decision contradicts a hit, say which one and why.

Query with two or three keywords, not a sentence. Search matches meaning
as well as words, so `sign-in failures` finds a note about "login
errors"; each hit's `via` says whether its words (`lexical`), its
meaning (`semantic`) or `both` matched. An entry with every word ranks
above one with only some, so `retry idempotency` and `tokens.css` work
as typed; a hit with only some of the words says `partial: true`, and
the result says `relaxed: true` when one is on the page. `matched` shows
the all-words expression that ran, `matched_any` the any-word one. For
an exact name, id or error string, pass `mode: lexical` to match its
characters and nothing else. Run two searches with different wording
before concluding nothing is there. A hit is a snippet, not the
document: read the doc with `tasqx_browse` (`action: get_memory`) on its
`id` (a long body comes in slices: pass `next_body_offset` back as
`body_offset` for the next), and a hit whose `source` reads `task:#<id>`
is an annotation — read that task with `tasqx_get_task` before acting on
it.

### Track multi-step work as tasks

A real unit of work — a feature, anything multi-step, anything that
could outlive this session or block something else — goes in the
backlog. A question, a single command or a one-line fix does not; do it
and move on.

- One project per repo or initiative. Check `tasqx_browse`
  `list_projects` before `tasqx_project`; name it after the repo so
  every session finds the same one.
- Decompose with `tasqx_add_task` (title, project, priority H/M/L, and
  `set: {estimate}`) and order the pieces with `tasqx_modify_task`
  (`action: depend`). Acceptance criteria go in the add's `checks`,
  where something can ask at completion time whether they were met;
  other context goes in an annotation, not the title.
- Pick work from `tasqx_list_tasks` with filter
  `project:<name> @working`. Blocked and waiting tasks are hidden there
  by design: an empty working set with open tasks means everything is
  blocked, not that the work is gone. The default row is compact —
  short_id, title, status, priority, urgency, blocked, due, project,
  tags — so pass `fields` for any other column, or `fields: []` for the
  whole row.
- Per task: `tasqx_get_task` with `brief: true` for everything you need
  before starting — the task, what each prerequisite concluded, and
  relevant memory under a query tasqx derives, so you supply no search
  terms. Then `tasqx_start_task`, do the work, annotate as it lands, and
  `tasqx_complete_task` naming in `checks_passed` what you actually
  proved and in `annotation` what was delivered. Its `unblocked` result
  names what to pick up next; pass token counts when you know them.
- Work that became obsolete is cancelled (`tasqx_modify_task` with
  `action: cancel`, or `tasqx cancel <id>`), never left open. Nothing in
  the backlog is hard-deleted.

### Day one: import what already exists

Memory starts empty, and an empty store makes the search rule a no-op —
if searches keep returning nothing, it was never seeded. From the repo
root, once per folder that holds markdown docs:

    tasqx memory import [YOUR DOCS DIRECTORY]

No MCP tool imports; run it in the shell, or ask me to run it. It is
non-recursive — a directory means its own `*.md` files. Re-running
replaces docs from the same source rather than duplicating, keyed on the
repo's directory name and each file's path inside the repo
(`clouter/README.md`), so any spelling of the directory finds the same
docs and two repos' files never replace each other.

### Store what the next session needs

Call `tasqx_memory` (`action: add`, `title`, `body`, `source`) when a
decision is made and we stop arguing about it, when you learn a
convention written down nowhere, when a session ends with work in
flight, and when you get something wrong and find out why. Record the
ruling *and* the why; a ruling without its reason gets reopened. Write
for retrieval: the words a future search will use in the title, the
ruling in the first line, the reasoning under it, and the repo or path
in `source`. Do not store what is already a file in the repo — import it
instead — and do not store transcripts, task lists or progress
narration; the backlog and its annotations already hold those.

When an entry turns out to be wrong, retract it rather than filing a
correction beside it: search ranks both with nothing to say which is
true. Read it with `tasqx_browse` `get_memory`, then remove it with
`tasqx_remove` (`object: memory`) on that id and add the corrected
entry. Removal is permanent — `tasqx undo` does not cover memory — so
remove only what you have read, and ask first if you did not write it.

### Annotate as the work happens

`tasqx_annotate_task` (`ref`, `body`) stores the body verbatim and
indexes it into the same store `tasqx_search_memory` reads — not
bookkeeping, but how the next session finds this work at all. Annotate
the approach when you start, every decision, blocker or change of
direction as it lands, and what was delivered, measured and deliberately
skipped before `tasqx_complete_task`. Only the body is indexed, never
the task title, so name the files, symbols and terms inside the note.
```

## Tune it

**The folder with documents.** Replace `[YOUR DOCS DIRECTORY]` with the folder of your
project. If you paste the text in a file for all your projects, write there that the
agent must look for the folder and ask you.

**An agent that may only read.** Leave out the parts about tracking, storing and
annotating.

## The one way re-importing bites

You can import the same folder again. The documents are replaced, not doubled.

This goes wrong when the folder of your project got another name. The old documents then
stay beside the new ones. The import says so, and gives the command that removes the old
one: `tasqx memory rm <id>`.

## Where this stops

An agent does not always follow its instructions, and in a long session it can forget
them. Look now and then at `tasqx list` and `tasqx memory list` to see whether it keeps
them up to date.
