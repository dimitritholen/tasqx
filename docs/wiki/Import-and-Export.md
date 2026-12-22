# Import and export

Make a copy of everything as one JSON file, and put it back later or on another
computer.

## tasqx export

```console
tasqx export --out backup.json
```

The file has your tasks, projects, [documents](Memory.md), [notes](Notes.md) and
their history. If the export fails halfway, the old file
stays as it was.

Without `--out` the JSON goes to the terminal, so you can send it to another program:

```console
tasqx export > backup.json
tasqx export | jq '[.tasks[] | select(.urgency > 15)]'
```

### Filtered exports and dependency edges

With a [filter](Finding-Tasks.md#the-filter-language) you export a part:

```console
tasqx export project:work --out work.json
```

The file then has:

- the tasks that match
- their projects
- the documents and notes of those projects
- the history of those tasks

It does not have documents without a project. Add `--include-unscoped` to get them too.

If an exported task waits for a task that is not in the file, that link is left out. The
command says how many:

```text
note: 1 dependency points outside the export, left out
```

### What a document carries

The file is one JSON object. These are the parts you may need in a script:

| Key | What it holds |
|---|---|
| `tasks` | The tasks, with their tags, notes, checks and dependencies |
| `projects` | The projects |
| `docs` | The documents in memory |
| `notes` | The notes |
| `links` | Links between tasks, documents and notes |
| `events` | The history |
| `default_project` | The name of the default project |
| `dropped_tasks`, `dropped_docs` and other `dropped_` keys | How many were left out |

The order in the file is always the same, so you can keep it in git and see what
changed.

## tasqx import

Puts the tasks of a file in your task file:

```console
tasqx import backup.json
```

```text
imported   2 tasks · 2 projects · 3 memory docs
```

Try it first. `--dry-run` shows what would happen and changes nothing:

```console
tasqx import backup.json --dry-run
```

To read from another program, use `-`:

```console
tasqx export | TASQX_DB=copy.db tasqx import -
```

### What happens to a task you already have

- **It has the same id.** The task from the file replaces yours, with its notes, checks
  and tags. To keep both sides, use [`--merge`](#merging-two-machines).
- **It is another task with the same number.** The new task gets the next free number.
  The command says so:

  ```text
  note: renumbered: #1 is taken here, so task 01a29a35-d8b6-79e2-a930-3e027ffc89d1 is now #3
  ```

  A quick note whose number is taken gets another one too, and is named by its first
  words.

Importing the same file twice makes no copies. If one thing in the file is wrong,
nothing is imported.

The default project: if you have one, it stays. If you have none, as in a new store,
the default project of the file becomes yours.

A project you already have keeps its own description:

<!-- fixture: import-conflict-echo -->
```console
note: project "api" kept its description here; the import's was "B's api
      description"
```

A document with a source you already have is not added again. The newest text wins.

### A field the schema does not name is rejected

If you write the JSON yourself, a task can have only these keys:

<!-- generated: import-task-keys -->

A wrong key stops the import, and the error names it. A note can have `id`, `body` and
`created`. `urgency` is allowed but not used, because tasqx works it out.

You can also import a plain list of tasks, without the object around it.

### A dangling edge is rejected, not repaired

If a task waits for a task that is not in the file and not in your task file, the import
stops. Export that task too, or remove the dependency from the file.

## Merging two machines

For two computers you use often, [sync](Syncing-Between-Machines.md) does this for you.
By hand it goes like this.

On computer A:

```console
tasqx export --out a.json
```

Copy `a.json` to computer B. There:

```console
tasqx import a.json --merge --dry-run
tasqx import a.json --merge
tasqx export --out b.json
```

Copy `b.json` to computer A. There:

```console
tasqx import b.json --merge
```

Both now have all the work. `--merge` keeps what each side added, and takes the last
change when both sides changed the same field. See
[what merges, and what wins](Syncing-Between-Machines.md#what-merges--and-what-wins).

## Checking a restore

Import the file into a new, empty task file, and look at it:

```console
TASQX_DB=restored.db tasqx import backup.json
TASQX_DB=restored.db tasqx report status
```

In PowerShell, run `$env:TASQX_DB = "restored.db"` first, and
`Remove-Item Env:TASQX_DB` after.

An export says what it leaves out, for example:

```text
Left out: 3 removed notes, 12 events earlier imports logged about themselves
```

These are the notes whose text you removed, and records of earlier imports. You need
neither.

## Good habits

Make a backup with the date in its name:

```console
tasqx export --out "backup-$(date +%F).json"
```

You can also copy the task file itself. Stop the daemon first.
`tasqx config store` prints where the file is.
