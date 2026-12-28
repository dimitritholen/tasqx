# tasqx wiki

tasqx keeps your tasks, and those of your AI agent, on your own computer. These pages
explain every command.

New here? [Install tasqx](Getting-Started.md), and then do your
[first tasks](First-Tasks.md).

## The commands, by what you're trying to do

### Projects

| Command | What it does | Page |
|---|---|---|
| `init` | Makes a project | [Projects](Projects.md#tasqx-init) |
| `use` | Chooses your default project | [Projects](Projects.md#tasqx-use) |
| `projects` | Lists your projects | [Projects](Projects.md#tasqx-projects) |
| `archive` | Puts a project away | [Projects](Projects.md#tasqx-archive) |
| `unarchive` | Brings it back | [Projects](Projects.md#tasqx-unarchive) |

### Write things down

| Command | What it does | Page |
|---|---|---|
| `add` | Adds a task | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-add) |
| `modify` | Changes a task | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-modify) |
| `tag`, `untag` | Puts a tag on a task, or takes it off | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-tag) |
| `check` | Says when a task is done | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-check) |
| `annotate` | Writes a note on a task | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-annotate) |
| `unannotate` | Removes the text of such a note, for good | [Adding and editing tasks](Adding-and-Editing-Tasks.md#tasqx-unannotate) |
| `note`, `notes` | Keeps an idea or a link that is not a task | [Notes](Notes.md) |

### Decide what to do

| Command | What it does | Page |
|---|---|---|
| `list` | Lists tasks | [Finding tasks](Finding-Tasks.md#tasqx-list) |
| `next` | Shows the task to do now | [Finding tasks](Finding-Tasks.md#tasqx-next) |
| `agenda` | Shows what comes up, day by day | [Finding tasks](Finding-Tasks.md#tasqx-agenda) |
| `show` | Shows everything about one task | [Finding tasks](Finding-Tasks.md#tasqx-show) |
| `why` | Explains the urgency of a task | [Finding tasks](Finding-Tasks.md#tasqx-why) |

### Do the work

| Command | What it does | Page |
|---|---|---|
| `brief` | Shows what to read before you start | [Working on tasks](Working-on-Tasks.md#tasqx-brief) |
| `pick` | Lets you look through tasks on a screen, and start one | [Working on tasks](Working-on-Tasks.md#tasqx-pick) |
| `start`, `stop` | Starts and stops the timer | [Working on tasks](Working-on-Tasks.md#tasqx-start) |
| `adjust` | Corrects the time on a task | [Working on tasks](Working-on-Tasks.md#tasqx-adjust) |
| `done` | Finishes a task | [Working on tasks](Working-on-Tasks.md#tasqx-done) |
| `cancel` | Cancels a task | [Working on tasks](Working-on-Tasks.md#tasqx-cancel) |
| `reopen` | Opens a finished or cancelled task again | [Working on tasks](Working-on-Tasks.md#tasqx-reopen) |
| `undo` | Takes back your last change, one step at a time | [Working on tasks](Working-on-Tasks.md#tasqx-undo) |
| `history` | Shows what happened to a task | [Working on tasks](Working-on-Tasks.md#tasqx-history) |
| `dep`, `undep` | Lets a task wait for another one | [Working on tasks](Working-on-Tasks.md#dependencies) |
| `triage`, `accept`, `decline`, `duplicate` | Answers proposed tasks | [Working on tasks](Working-on-Tasks.md#tasqx-triage) |
| `git` | Lets a pull request start or finish its task | [Working on tasks](Working-on-Tasks.md#tasqx-git) |

### See the bigger picture

| Command | What it does | Page |
|---|---|---|
| `dashboard` | Shows tasks, projects and charts on one screen | [Dashboard and live view](Dashboard-and-Live-View.md#tasqx-dashboard) |
| `watch` | Shows a list that updates itself | [Dashboard and live view](Dashboard-and-Live-View.md#tasqx-watch) |
| `board` | Opens a board in your browser | [Dashboard and live view](Dashboard-and-Live-View.md#tasqx-board) |
| `report` | Counts tasks, time and tokens | [Reports and charts](Reports-and-Charts.md#tasqx-report) |
| `chart` | Draws a chart | [Reports and charts](Reports-and-Charts.md#tasqx-chart) |

### Work with AI agents

| Command | What it does | Page |
|---|---|---|
| `setup` | Connects Claude Code, Codex and Gemini | [Connect your agent](Connect-Your-Agent.md#tasqx-setup) |
| `mcp` | The server that an AI tool talks to | [Connect your agent](Connect-Your-Agent.md#tasqx-mcp) |
| `work` | Starts an agent on a task | [Several agents](Several-Agents.md#tasqx-work) |
| `claim`, `release` | Holds a task for one agent, and lets it go | [Working on tasks](Working-on-Tasks.md#tasqx-claim) |
| `memory` | Keeps and searches documents | [Memory](Memory.md) |
| `tokens` | Repairs token counts | [Token accounting](../guides/token-accounting.md#tasqx-tokens) |
| `hook` | Used by `work`. You do not run it yourself | [Several agents](Several-Agents.md#tasqx-hook) |

### Settings and data

| Command | What it does | Page |
|---|---|---|
| `config` | Shows and changes settings | [Settings and themes](Settings-and-Themes.md#tasqx-config) |
| `theme` | Chooses the colours | [Settings and themes](Settings-and-Themes.md#tasqx-theme) |
| `completions` | Turns on completion with `tab` | [Settings and themes](Settings-and-Themes.md#shell-completion) |
| `export`, `import` | Makes a copy, and puts it back | [Import and export](Import-and-Export.md) |
| `sync` | Shares your tasks between computers | [Syncing between machines](Syncing-Between-Machines.md#tasqx-sync) |
| `daemon` | Runs in the background for live screens and reminders | [The daemon](The-Daemon.md#tasqx-daemon) |
| `api` | Sends one JSON request | [Connect your agent](Connect-Your-Agent.md#tasqx-api) |
| `manual`, `docs` | Opens the built-in guides | [First tasks](First-Tasks.md#getting-help) |
| `about` | Shows the version and where your tasks are | [First tasks](First-Tasks.md#tasqx-about) |

## Topic pages

- [Desktop app](Desktop-App.md): the same tasks in a window.
- [Dates, reminders and recurrence](Dates-Reminders-and-Recurrence.md): how to write
  `due:friday`, `remind:-1h` and `repeat:"every 3 days"`.
- [The filter language](Finding-Tasks.md#the-filter-language): how to list only some
  tasks.
- [Several agents](Several-Agents.md): how agents stay out of each other's work.
- [Exit codes and files](Exit-Codes-and-Files.md): what a script needs to know.

## A few things that are true everywhere

- **A task has a number.** Where a command wants `<ref>`, use the number from the list:
  `tasqx done 42`.
- **`--json` gives JSON.** Use it for scripts, with any command that prints a result.
- **Exit codes** are the same for every command: `0` it worked, `1` something failed
  inside tasqx, `2` the command was wrong, `4` not found, `5` conflict, `6` this API
  version is not supported.
- **You cannot delete a task.** `cancel` takes it out of your list, and `reopen` brings
  it back. You can remove the text of a note or a document for good. Those commands say
  so.

## Honest edges

- `tasqx undo` cannot take back everything, such as a `claim` or a `reopen`. It then names
  the command that can. There is no redo yet.
- On the full screens you can start a task, but not edit or finish one. Use a command,
  the [board](Dashboard-and-Live-View.md#tasqx-board) or the
  [desktop app](Desktop-App.md) for that.
- There are no plugins.
