# Desktop app

Tasqx Desktop shows the same tasks in a window. It has no store of its own: it
talks to a running [daemon](The-Daemon.md).

[Install the CLI](Getting-Started.md) first, then keep this running in a terminal:

```console
tasqx daemon
```

The app looks for the daemon at the same address as the CLI. If you set
`TASQX_SOCK` for the daemon, set it for the app too.

![The dashboard of Tasqx Desktop](img/desktop-dashboard-light.webp)

## The screens

The bar on the left has the screens:

| Screen | What it shows |
|---|---|
| Dashboard | Counts, the tasks to do now, your projects, tasks done per day, and what changed last |
| Tasks | A list you can filter and sort, with the task pane beside it |
| Projects | Each project with its open and done tasks. You can add, archive and unarchive one, and set the default |
| Memory | Your documents and the notes written on tasks. You can search, add, change and import them |
| Notes | Quick notes, which are not tasks yet |
| Graph | Tasks, documents and projects, and the links between them |
| Charts | Four charts of your work |
| Reports | Counts, estimates and tracked time, by project, status or priority |
| Settings | The theme, the update check, the connection to the daemon, and [sync](#sync) |

A task with `▷` and `stalled 3d` is active but had
[no progress](Finding-Tasks.md#tasks-without-progress) for three days. The dashboard
names the one that has gone longest without it. The app does not stop or close it.

Under Tasks are four saved lists: Today, Blocked, Triage, and Done, last 7 days.

## Finding a task

Press `Ctrl K` on any screen and type words of the title, the number (with
or without a `#`) or words of an annotation. The list shows the project of each task, and what the
annotation says when the task was found by that. Finished tasks are found too. Press `Enter`
to open the task on Tasks. The filter you have there stays.

The numbers at the top of Tasks are of the list below it, with its filter and all its
pages.

## Triage

Triage is the inbox of what agents propose. It lists the proposals oldest first,
each with the tool that filed it and the task it was found on. A proposal is not
in your working list until you accept it. Select one to read it in the task pane,
then decide:

| Key | Decision | What happens |
|---|---|---|
| `y` | Accept | It becomes an open task |
| `x` | Decline | It is cancelled. You can give a reason, which is kept as an annotation |
| `u` | Duplicate | You pick the task it repeats, by number or by words of its title. The proposal is cancelled and its annotations move to that task |

After a decision the next proposal is selected, so you can go through the list
with one key for each. Press `j` to start. When somebody else handled a proposal
first, for example in a terminal, the pane says what was decided. A proposal that
is open on another screen has the same three buttons.

When a proposal changes while you type a reason or look for the task it repeats,
the form says so and keeps what you typed. Press **I have read it** once you have
read the change; until then nothing is decided.

`tasqx add --triage` files a proposal. With `mcp.add_status = triage` a task
that an agent adds over MCP lands here too, unless the agent gives it a status.

Every screen follows what changes elsewhere, such as in the terminal or by an
agent. While you move the graph or have something selected in it, it stays as
it is, and a notice offers the newer one.

## Graph

Drag the drawing to move it. Hold `Ctrl` and turn the wheel to zoom in or out at
the pointer, or pinch on a touchpad. On a Mac `⌘` works too. Without `Ctrl` the
wheel scrolls the page.

Click a node or a link to read it on the right. To select nothing again, click an
empty part of the drawing, or press `Esc` until the pane and then the selection
are gone. The graph then shows what changed meanwhile.

## Projects

Click a project to see its tasks. **New project** adds one, with a name and, if
you want, a description. **Set default** makes a project the one that new tasks go
to when you name none.

**Archive** first says how many open tasks are left in the project, and whether it
is your default. When you confirm, it counts them again, and asks once more if the
number changed. The tasks are not changed, but the working list and `tasqx next`
leave them out. Archiving your default project clears the default.

Archived projects are hidden. Turn on **Show archived** to see them, and press
**Unarchive** to put one back. That does not make it the default again.

## Memory

Select a document to read it on the right. **Edit** changes its title, its text,
its project and whether it is standing. A standing document is sent to every
agent session when it starts, in its project or, without one, in every project.
When the document changes while you edit it, the form keeps what you typed and
saves nothing until you press **I have read it**, under the text as it is stored now.

**Import files** reads a folder of markdown, or one `.md` file. Choose the folder
or type its whole path. Each `.md` file in it becomes a document; folders inside
it are not read. The app then says how many were added, changed and skipped. When
a file cannot be read, nothing is imported and the app names that file. The daemon
reads the files, so the path is one on the computer of the daemon.

An imported document stays tied to its file. An edit in the app stays until the
file changes or is imported again; then the text of the file replaces it. To keep
a change, make it in the file. **Refresh from files** reads every file that
changed again, and **Refresh from its file** does that for the open document. When
a file is gone or empty, its document stays as it was and the app names the file.

**Stale references** finds the files and names in a document that are gone from
its repository. Give the folder of the repository and press **Check**. It works for
a document of that repository: the one its source starts with, or, when its source
names none, its project. A path whose first folder is gone too is left out.

## Selecting several tasks

On Tasks you can select several tasks and complete, cancel or change them at once.

| With the mouse | With the keys | What it does |
|---|---|---|
| `Ctrl` click | `Ctrl ↑` or `Ctrl ↓` to go there, then `Space` | Add a task to the selection, or take it out |
| `Shift` click | `Shift ↑` or `Shift ↓` | Select everything from the task you chose last |
| | `Ctrl A` | Select all tasks that the filter gives, on every page, up to 10,000 |
| **Clear**, or a click on a task | `Esc` | Go back to one task |

On a Mac, use `⌘` for `Ctrl`. The bar at the top says how many tasks are selected. Each of
them has a check mark in the list; the open task keeps its edge on the left.

`Ctrl A` in a long list takes a moment. Until all tasks are there you cannot change any task;
`Esc` stops it.

Press **Change** beside the count, or Enter, to open the pane on the selection, and choose
**Done** or **Cancel tasks** there. `d` asks to complete all of them. The app first
shows which tasks it would change, and nothing changes before you say yes. When one of them
cannot change, for example because something blocks it, it says which and why. Then nothing
changes at all, until you take that task out of the selection.

Under those buttons you can give all of them another project, priority or due date, and add or
remove tags. Fill in only what has to change and press **Change…**. Type `none` as the due date
to clear it. You can remove a tag only when all the selected tasks have it. What you filled in
stays until you send it, or until you end the selection with **Clear** or `Esc`.

It is one change: one **Undo**, or one `Ctrl Z`, brings all of them back.

A task that leaves the list, because it was completed somewhere else or because you changed
the filter, leaves the selection too. Another page or another order changes nothing. When you
open another screen, the selection ends.

## The task pane

Select a task and press `i`, or press Enter. The pane opens on the right.

![A task open in the task pane](img/desktop-task-pane-light.webp)

At the top are Start or Stop, Done and Edit. When someone else has
[claimed](Working-on-Tasks.md#tasqx-claim) the task, the app says who and asks before
Start, Stop, Done and Cancel. Below them are the fields of the
task, its checks, the tasks it is linked to, and its annotations. You can add a
tag, a check, a link or an annotation in the pane. Every change goes to the daemon at once, so
the CLI and other windows see it.

## Charts

![The burn-up chart](img/desktop-charts-light.webp)

| Chart | What it shows |
|---|---|
| Dependencies | Which task waits for which |
| Shape | Your open tasks as blocks, by project and tag |
| Flow | A burn-up: all tasks and the done tasks over time. The gap is the open work |
| Sky | Your tasks in 3D |

Dependencies, Shape and Flow have a Data table below them, with the same facts as
text. Above the charts you choose a project and a period of 4 weeks, 8 weeks or a
quarter.

## Keys

Press `?` to see the keys of the screen you are on. These work everywhere:

| Key | What it does |
|---|---|
| `Ctrl K` | Find a task, or run a command |
| `Ctrl Z` | Undo your last change to a task. Press again for the one before it; it stops at one that cannot be undone |
| `Ctrl Y` or `Ctrl Shift Z` | Redo what you undid last |
| `g`, then a letter | Go to a screen, for example `g t` for Tasks |
| `i` | Open or close the task pane |
| `r` | Load again. When offline, try to connect now |
| `Esc` | Close the dialog, leave the text field, go back from several selected tasks to one, close the pane, then clear the filter; on Graph clear the selection. One at a time |

In a list, `j` and `k` move, `n` makes a new task, `s` starts or stops it, and
`d` marks it done. A letter does nothing while you type in a text field or are on a
button of a form.

On Tasks, a new task starts with the project and the tags of the filter. A filter with
quotes, brackets or `or` gives an empty form. When the filter hides the task you made,
a line above the list says so and names its project; press **Open** there to read the
task. With a form still open, `n` goes back to it and keeps what you typed.

## Undo and redo

After a change to a task, a line at the bottom says what it did, with an **Undo** button
that takes back that change, also when others came after it. The line goes away after 20
seconds. `Ctrl Z` still works then, and on a Mac `⌘ Z`. A save that changed nothing gives no
line.

`Ctrl Z` takes back the last change you made to a task anywhere, so one from the command
line too. The line names the task that came back. In a text field these keys change only
the text, and they do nothing while a question or a dialog is open.

A change is not undone when the task was changed again after it in a way that stands on it,
and the line says so. `Ctrl Z` never skips your last change to undo an older one: when that
change cannot be undone, the line says so and nothing changes.

There is no **Undo** button after you reopen a task, or start one that somebody else had
claimed, because those cannot be undone. A check, a new blocker, a link and the removal of a
note cannot be undone either, and have no line. The button also goes when the change is
undone somewhere else. With a daemon older than the app there may be no line at all: update
tasqx and restart its daemon. See [tasqx undo](Working-on-Tasks.md#tasqx-undo).

## Sync

**Settings**, Sync, shows where the shared copy is, when this computer last synced, and
if the copy is encrypted. Press **Sync now** to sync. The app then says what came in and
if it sent anything. When a task got another number because two computers used the same
one, it lists the old and the new number. You can go on working while a sync runs.

**Sync automatically** turns [automatic sync](Syncing-Between-Machines.md#sync-by-itself) on
or off. It is the setting `sync.automatic`.

When a sync fails and is tried again, only Settings says so. When you have to do
something first, every other screen shows a line that leads to what to do.

You set sync up in a terminal, with
[`tasqx sync setup`](Syncing-Between-Machines.md).
The app cannot do that yet.

## When the daemon stops

The app shows Offline, the address it tried, and what the screen last read. The
notice says when that was, for example `snapshot 13:58`. A screen that has not
read anything since the app started has nothing to show, and says so.

You can still read what is on the screen. When you change a filter, a sort, a page
or a search, a line says that it applies once tasqx is back, and the list stays as
it was. A task or a memory result that the app has not read yet says that it is not
loaded, and loads once tasqx is back. Buttons that change something are off until the
daemon answers again. What you were typing stays, and you can save it then. The app
tries again every few seconds, or press `r`.

**Settings**, Connection, shows the address the app uses.

## Get the installer

The installers are on the
[Releases page](https://github.com/dimitritholen/tasqx/releases). Each name
starts with `tasqx-desktop-` and the version. Take the one for your system:

| System | The name ends in | How to install |
|---|---|---|
| Windows (x64) | `windows-x64-setup.exe` | Open it. Installs for you alone |
| Windows (x64), for every user | `windows-x64.msi` | Open it. Asks for administrator rights |
| macOS (Apple silicon) | `macos-arm64.dmg` | Open it and drag the app to Applications |
| Debian, Ubuntu (x64) | `linux-x64.deb` | `sudo apt install ./<file>` |
| Fedora (x64) | `linux-x64.rpm` | `sudo dnf install ./<file>` |
| openSUSE (x64) | `linux-x64.rpm` | `sudo zypper install --allow-unsigned-rpm ./<file>` |
| Ubuntu 26.04 or newer (x64), without installing | `linux-x64.AppImage` | `chmod +x <file>`, then run it |

There is no build for Intel Macs, ARM Windows or ARM Linux. Releases before
v0.17.0 have no installers. On a newer release they arrive some time after the
command-line files. Use them once the "Tasqx Desktop" section of the release
notes lists them. While it says that they are not confirmed yet, take the release
before it, or come back later.

## On Linux

On Linux we started the v0.17.0 packages on Debian 12 and 13, Ubuntu 22.04,
24.04 and 26.04, Fedora 41 and 43, openSUSE Leap 16.0 and openSUSE Tumbleweed.
Other versions may work. The AppImage carries the libraries of the system it was built
on and needs glibc 2.43, so it does not start on Debian 13, Ubuntu 24.04 or
Fedora 43. Take the `.deb` or `.rpm` there. If it stops with a FUSE error, start
it with `APPIMAGE_EXTRACT_AND_RUN=1 ./<file>`; it then unpacks itself first.

## The first start

Nobody has signed these files, so your system warns about them:

- **Windows** (SmartScreen) says "Windows protected your PC". Choose
  **More info**, then **Run anyway**. On a PC your employer manages, that choice
  can be missing.
- **macOS** (Gatekeeper) refuses the first start, because Apple has not checked
  the app. Close that message, open System Settings, Privacy & Security, scroll
  down and choose **Open Anyway**. macOS may ask once more, and for your
  password. You do this once per version.

Each file has a `.sha256` beside it. As with the CLI, it shows that the download
is whole, not who built it.

## Updates

The app never updates itself. Settings has **Check for a newer release**, off
until you turn it on, which links the release page. To update, install the new
file over the old one.
