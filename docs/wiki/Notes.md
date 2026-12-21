# Notes

A note is for something you want to write down quickly: an idea, or a link to read
later. It is not a task. It has no due date, and it is not in your lists or reports.

When a note turns out to matter, make it a [task or a document](#promote-a-note).

## tasqx note

Writes a note. Everything after `note` is the text:

```console
tasqx note try the new tracing exporter
tasqx note https://www.rfc-editor.org/rfc/rfc9457 --project api
```

`--project` puts the note with a project. Put quotes around text with characters such
as `#`, `*`, `?` or `&`, which your shell would change.

Notes have their own numbers. Note 3 and task 3 are two different things.

Use the number to read or change a note:

| Command | What it does |
|---|---|
| `tasqx note 3` | Shows the whole note |
| `tasqx note 3 edit try the OTLP exporter` | Replaces the text |
| `tasqx note 3 archive` | Puts it away |
| `tasqx note 3 unarchive` | Brings it back |
| `tasqx note 3 rm` | Removes it for good. `tasqx undo` cannot bring it back |

The number comes first. `tasqx note archive 7` is refused, and the error shows the
right order. If your text starts with a number or a dash, put `--` before it:

```console
tasqx note -- -5 degrees tonight
```

To add a note **to a task**, use
[`tasqx annotate`](Adding-and-Editing-Tasks.md#tasqx-annotate).

## tasqx notes

Lists your notes, the newest first.

<!-- fixture: notes -->
```console
$ tasqx notes
2 notes

ID  NOTE                                                PROJECT  ADDED
2   idea: a dark-mode toggle in the docs header                  yesterday
1   read https://www.rfc-editor.org/rfc/rfc9457 be…  ↗  api      2d ago
```

`↗` means that the note has a link.

| Option | Shows |
|---|---|
| `--links` | Notes with a link |
| `--search exporter` | Notes with this text |
| `--project api` | Notes in this project |
| `--archived` | Notes you put away |
| `--all` | Notes you put away and the others |

### The notes browser

In a terminal, `tasqx notes` opens a full screen. In a pipe it prints the table above.

<!-- fixture: notes-browser -->
```text
 NOTES                                                       newest first
 ▸ #2   idea: a dark-mode toggle in the docs header             yesterday
        no project
   #1 ↗ read https://www.rfc-editor.org/rfc/rfc9457 before th…     2d ago
```

| Key | What it does |
|---|---|
| `j`, `k` or the arrows | Move down and up. `g` and `G` go to the first and last note |
| `enter` | Read the whole note. `esc` goes back |
| `/` | Search |
| `l` | Show only notes with a link, or all of them again |
| `a` | Put a note away, or bring it back |
| `t` | Make it a task |
| `m` | Make it a document in memory |
| `x` | Remove it. Press `y` to confirm. Any other key keeps it |
| `q` | Leave |

The [dashboard](Dashboard-and-Live-View.md#tasqx-dashboard) opens the same screen with
`N`.

## Promote a note

Make it a task:

```console
tasqx note 3 promote task
tasqx note 3 promote task --title "Evaluate the OTLP exporter"
```

The task goes to the project of the note, or to your default project. Without
`--title`, the first line of the note is the title. The rest of the text becomes a note
on the task.

Or make it a document in [memory](Memory.md):

```console
tasqx note 3 promote memory --title "Tracing exporters we tried"
```

The note is then put away. You cannot promote it a second time, or bring it back.

## Notes, tasks, memory and triage

| | Note | Task | Proposal | Memory |
|---|---|---|---|---|
| Use it for | A thought | Work you will do | Work someone suggests | Knowledge to keep |
| Is it in your lists? | No | Yes | After you accept it | No |
| Does `memory search` find it? | No | Its notes | Its notes | Yes |

A proposal is a task that waits for your answer. See
[`tasqx triage`](Working-on-Tasks.md#tasqx-triage).

Agents use the MCP tools `tasqx_note`, `tasqx_browse` and `tasqx_remove` for notes.
