# tasqx wiki

tasqx is the organiser for your AI: a backlog, a memory and a brief for your
coding agent, and a task manager that lives in your terminal. Every tasqx
command, explained in plain language. Each page covers a group of
commands that belong together; every command has its own heading, with its
aliases next to it.

New here? [Install tasqx](Getting-Started.md), then do your
**[first tasks](First-Tasks.md)**.

## The commands, by what you're trying to do

**Set up and organize**

| Command | What it does | Page |
|---|---|---|
| `init` | Create a project | [Projects](Projects.md#tasqx-init) |
| `use` | Choose your default project | [Projects](Projects.md#tasqx-use) |
| `projects` | List your projects | [Projects](Projects.md#tasqx-projects) |
| `archive` | Retire a project | [Projects](Projects.md#tasqx-archive) |
| `unarchive` | Bring a retired project back | [Projects](Projects.md#tasqx-unarchive) |

**Write things down**

| Command | What it does | Page |
|---|---|---|
| `add` | Capture a task | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-add) |
| `modify` | Change a task | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-modify) |
| `tag` / `untag` | Label a task, or unlabel it | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-tag) |
| `annotate` | Attach a note to a task | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-annotate) |
| `unannotate` | Scrub one annotation's text, for good | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-unannotate) |
| `note` / `notes` | Jot down an idea or a link, outside the backlog | [Notes](Notes.md) |

**Decide what to do**

| Command | What it does | Page |
|---|---|---|
| `list` | See tasks, filtered any way you like | [Finding Tasks](Finding-Tasks.md#tasqx-list) |
| `next` | The one task to do now | [Finding Tasks](Finding-Tasks.md#tasqx-next) |
| `agenda` | What's coming up, day by day | [Finding Tasks](Finding-Tasks.md#tasqx-agenda) |
| `show` | One task, in full detail | [Finding Tasks](Finding-Tasks.md#tasqx-show) |
| `why` | Why a task ranks where it does | [Finding Tasks](Finding-Tasks.md#tasqx-why) |

**Do the work**

| Command | What it does | Page |
|---|---|---|
| `brief` | Everything needed before starting a task, in one read | [Working on Tasks](Working-on-Tasks.md#tasqx-brief) |
| `check` | Acceptance criteria: add, mark, drop | [Adding and Editing Tasks](Adding-and-Editing-Tasks.md#tasqx-check) |
| `start` / `stop` | Track time on a task | [Working on Tasks](Working-on-Tasks.md#tasqx-start) |
| `claim` | Hold a task so other agents skip it | [Working on Tasks](Working-on-Tasks.md#tasqx-claim) |
| `release` | Give a claim up | [Working on Tasks](Working-on-Tasks.md#tasqx-release) |
| `adjust` | Correct the time tracked on a task | [Working on Tasks](Working-on-Tasks.md#tasqx-adjust) |
| `done` | Complete a task | [Working on Tasks](Working-on-Tasks.md#tasqx-done) |
| `cancel` | Cancel a task (reversibly) | [Working on Tasks](Working-on-Tasks.md#tasqx-cancel) |
| `reopen` | Bring a finished task back | [Working on Tasks](Working-on-Tasks.md#tasqx-reopen) |
| `triage` / `accept` / `decline` / `duplicate` | Review proposed tasks before they join the backlog | [Working on Tasks](Working-on-Tasks.md#tasqx-triage) |
| `pick` | Browse tasks on a full screen, read one, and start it | [Working on Tasks](Working-on-Tasks.md#tasqx-pick) |
| `undo` | Take back the last change | [Working on Tasks](Working-on-Tasks.md#tasqx-undo) |
| `history` | See what happened to a task | [Working on Tasks](Working-on-Tasks.md#tasqx-history) |
| `git` | Let a pull request start or complete its task | [Working on Tasks](Working-on-Tasks.md#tasqx-git) |
| `dep` / `undep` | Say "this waits on that" | [Working on Tasks](Working-on-Tasks.md#dependencies) |

**See the bigger picture**

| Command | What it does | Page |
|---|---|---|
| `dashboard` | Full-screen overview of everything | [Dashboard and Live View](Dashboard-and-Live-View.md#tasqx-dashboard) |
| `watch` | A task list that updates itself | [Dashboard and Live View](Dashboard-and-Live-View.md#tasqx-watch) |
| `board` | The live view as a browser kanban you drag cards on | [Dashboard and Live View](Dashboard-and-Live-View.md#tasqx-board) |
| `report` | Summary counts, in the terminal or as HTML | [Reports and Charts](Reports-and-Charts.md#tasqx-report) |
| `chart` | Throughput, heatmap and burndown charts | [Reports and Charts](Reports-and-Charts.md#tasqx-chart) |

**Remember and automate**

| Command | What it does | Page |
|---|---|---|
| `memory` | Store and search knowledge | [Memory](Memory.md) |
| `setup` | Connect tasqx to Claude Code: MCP server and skills | [Connect your agent](Connect-Your-Agent.md#tasqx-setup) |
| `mcp` | The built-in server for AI agents | [Connect your agent](Connect-Your-Agent.md#tasqx-mcp) |
| `api` | Call the JSON API directly | [Connect your agent](Connect-Your-Agent.md#tasqx-api) |
| `hook` | The hook command `tasqx work` registers with the agent | [Several agents](Several-Agents.md#tasqx-hook) |
| `daemon` | A long-running server for live updates | [The daemon](The-Daemon.md#tasqx-daemon) |
| `tokens` | Repair AI token accounting | [Token accounting](../guides/token-accounting.md#tasqx-tokens) |

**Housekeeping**

| Command | What it does | Page |
|---|---|---|
| `export` / `import` | Back up and restore as JSON | [Import and Export](Import-and-Export.md) |
| `sync` | Merge this store with another machine's, over a shared remote | [Syncing Between Machines](Syncing-Between-Machines.md#tasqx-sync) |
| `config` | Read and change settings | [Settings and Themes](Settings-and-Themes.md#tasqx-config) |
| `theme` | Browse and pick a color theme | [Settings and Themes](Settings-and-Themes.md#tasqx-theme) |
| `completions` | Turn on Tab completion | [Settings and Themes](Settings-and-Themes.md#shell-completion) |
| `manual` / `docs` | The built-in guides | [First tasks](First-Tasks.md#getting-help) |
| `about` | Who made it, and which build this is | [First tasks](First-Tasks.md#tasqx-about) |

## Topic pages

- [Desktop app](Desktop-App.md): the same tasks in a window.
- [Connect your agent](Connect-Your-Agent.md): the MCP server, per client.
- [Several agents](Several-Agents.md): claims, proposals and `tasqx work`.
- [The daemon](The-Daemon.md): what needs it, and where it listens.
- [Exit codes and files](Exit-Codes-and-Files.md): what a script can rely on.
- [Dates, Reminders and Recurrence](Dates-Reminders-and-Recurrence.md) — how
  `due:friday`, `repeat:"every monday"` and `remind:-1h` work.
- [Finding Tasks](Finding-Tasks.md#the-filter-language) — the filter language
  that every listing command understands.
- [Syncing Between Machines](Syncing-Between-Machines.md) — no-account start
  with a shared folder, Cloudflare R2 step by step, what merges and wins.

## A few things that are true everywhere

- **Task references.** Wherever a command wants `<ref>`, give it the short id
  you see in every list (`tasqx done 42`). The full UUID works too.
- **`--json` everywhere.** Every command that produces a result accepts
  `--json` and prints the raw API answer instead of the human table. Great for
  scripts.
- **Exit codes mean something.** `0` ok, `1` failed before or beneath the
  request (the store could not be opened, a write failed, `watch` had no daemon
  to follow, or the engine returned `internal`), `2` bad request, `4` not found,
  `5` conflict (including a store another writer kept locked past the busy
  timeout: retry once it finishes), `6` unsupported API version. They don't
  change between releases.
- **Nothing is silently destroyed.** There is no command that deletes a task:
  `cancel` is reversible with `reopen`, and every change lands in an
  append-only event log. The one exception is an import or sync that folds a
  duplicated recurring occurrence into its survivor; it reports each fold.
  Only a note, an annotation or a memory doc can be removed for good;
  `unannotate` and `note rm` say they are permanent and outside `undo`.

## Honest edges

`tasqx undo` is narrow on purpose: it reverses the newest event only, over
twelve operations, and refuses everything else by name along with the verb that
does take it back. `tasqx agenda` is a day-grouped list, not the week grid the
spec sketched. The full-screen views (`tasqx dashboard`, `tasqx pick`, the memory
browser, `tasqx config edit`, `tasqx setup`) let you browse and start work, but
not edit or complete a task in place. Plugins are specified in
`DESIGN.md` and don't exist yet; they were designed alongside sync, which has
shipped, so adding them later doesn't touch the data model, but "designed" is
doing a lot of work in that sentence.
