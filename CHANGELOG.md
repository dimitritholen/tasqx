# Changelog

What changed in each tasqx release, newest first. Every release also lists its
commits on the [releases page](https://github.com/dimitritholen/tasqx/releases),
where the binaries, checksums and installers are.

## Unreleased

### Changed

- `done`, `cancel`, `modify`, `tag` and `untag` take several tasks: `tasqx done 1 3`. All of them change
  as one step, or none does. A tag of only digits now needs its plus: `tasqx tag 2 +2026` (D393).
- `done`, `cancel` and `modify` take a range or a filter: `tasqx done 3-6`, `tasqx cancel project:web +old`.
  The tasks are shown first, and only a `y` changes them. `--yes` leaves out the question (D393).
- `tasqx modify 1 3 --move-due 1w` moves each due date from where it is, also with a range or a
  filter; in the API it is `set: {move_due: "1w"}` (D393).
- `modify` with a field and a tag is one step, so one `undo` takes both back. With `--json` its
  `_rev` is then the last one, after the tag (D393).
- `modify` prints the title it replaced, after `was`, and `task.modify` answers it as
  `previous_title`.
- An answer of the JSON API has `step` beside `result` when the call wrote a step: its number, as
  `tasqx undo --list` shows it. The rows of `event.list` have it too. Whether a step can be undone
  is for `event.revert` to say (D396).

### Fixed

- `tasqx modify 2 3` renamed task 2 to "3", and `tasqx modify 4 due:` renamed task 4 to
  "due:". Both are refused now and change nothing (D385).
- `tasqx add "Call +31612345678 back"` took the phone number out of the title and made it
  a tag. It stays in the title, in `add` and in `modify`, also when it is written with
  spaces. `tasqx untag` still takes such a tag off (D385).
- **`tasqx list --fields` shows the fields you ask for** (D386). The terminal drew its usual
  table around them, and a field you had not asked for was filled in with a value that was not
  true, such as urgency `0.0`. The table now has your fields, in your order. A field that does
  not fit in your terminal is named under the table.
- **Titles and project names sort by letter** (D386). `list --sort title` put every capital
  before every small letter, so `Zebra` came before `apple`. `tasqx projects`, and the
  `project.list` call behind it, now use the same order, so a script that reads its rows by
  position can find them in another place. `list --sort` also takes `project` and `status`.

## 0.20.0

Days and times are now those of your own clock: `due:17:00` is 17:00 where you are,
and `today` is your day. The desktop app shows how sync stands and syncs at a press.
Task files that lie in one folder each have sync settings of their own. And a wrong
token count can be corrected. Your store needs no migration.

### Upgrading

- **Times read as another hour** (D382). Nothing in your store moves, but a deadline
  or reminder that you typed as `17:00` was stored as 17:00 UTC. In Amsterdam it now
  says 18:00 in winter and 19:00 in summer, and in New York 12:00 or 13:00. If you meant
  17:00 on your own clock, set it again.
- **Scripts and agents that type a time need a `Z` for UTC,** such as
  `2026-12-21T17:00Z`, with the date in front. Without it, the time is now local (D382).
  `--json` and `tasqx export` still write UTC, with a `Z`. The time zone is that of the
  computer; many servers are in UTC. `tasqx about` shows it, and `TZ` sets another one.
- **A day begins and ends at your own midnight** (D377), no longer at midnight UTC. No
  date in your store changes. But a task without a time is late when the day is over
  where you are: at UTC+1 an hour earlier than before, and in New York five hours later.
  A `wait`, a scheduled day and a reminder on a day move in the same way. Charts and
  reports can count a task that was finished near midnight on another day.
- **Restart `tasqx daemon` and your agent's session** after the upgrade, and update the
  desktop app and `tasqx` together. While a daemon of 0.19.0 runs, it still takes a time
  that you type as UTC, and nothing says so.
- **Windows: do you run the daemon as administrator?** Then stop the old one, and start
  it again in an ordinary terminal (D383). The new version sends nothing to an old
  daemon that runs as administrator.
- **Sync goes on without a new setup** (D374). There is one exception: when more than
  one task file in a folder was set up through the same connector, `tasqx sync` can stop,
  because it cannot tell whose settings are there. It sends nothing then. Run `tasqx sync
  setup` for that task file, and choose its place again.
- **Put 0.20.0 on every computer that syncs.** 0.19.0 and 0.20.0 can share one folder
  until then, with two differences. A token count that you corrected or removed still
  counts on the older one, and each `tasqx sync` by hand sends the file again. And when
  both finish the same repeating task around the day the clock changes, you can get
  the next one twice, an hour apart.
- **Going back to 0.19.0 works, but not for sync after a new setup.** 0.19.0 opens the
  store and reads what 0.20.0 wrote. It shows and takes times in UTC again. It also syncs,
  until you run `tasqx sync setup` or `sync join` with 0.20.0. After that it stops with
  "is not a valid sync state" and sends nothing. To go on with 0.19.0, remove
  `tasks.db.sync.json`, which lies next to your task file, and run `tasqx sync setup`
  with 0.19.0. Your tasks and the shared copy stay.

### Added

- **Desktop: sync has a place in Settings** (D379, D380). It shows where the shared copy
  is and when you last synced, syncs at a press, and turns automatic sync on or off. When
  you have to do something, every screen says so. You still set sync up in a terminal. See
  [Desktop app](https://github.com/dimitritholen/tasqx/blob/v0.20.0/docs/wiki/Desktop-App.md#sync).
- **A wrong token count can be corrected** (D375). Counts add up, so a second one only
  made it worse. `tasqx tokens add <task> --total N --correct` replaces all your own
  counts on it, and an agent does the same with `correct: true` on `tasqx_work`, action
  `add_tokens`. Measured counts and those of others stay. `tasqx history` shows the old
  and the new number, and `tasqx undo` takes the correction back. It cannot replace a
  count that 0.19.0 or older recorded, because nothing says whose that is.
- **A program can ask the daemon how sync stands, start one, and turn automatic sync on
  or off** (D379, D380): `sync.status`, `sync.start` and `sync.automatic` in the JSON API.
  `tasqx sync --status --json` also names the `place` of the shared copy, and the
  `problem` when you have to act. With `--json`, a refusal of `tasqx sync setup` or `sync
  join` has a `reason` in `data`, such as `wrong_passphrase` or `copy_gone` (D381).
- **Desktop: a task that someone else has claimed is no dead end any more** (D376).
  Done, Start, Stop and Cancel ask by name first: "builder-2 is working on this task.
  Mark it done anyway?" In the JSON API `task.start` takes `force_claim`, and a refusal
  over a claim has the holder in `data.claimed_by`.

### Changed

- **Times are on your own clock, wherever you type or read one** (D382): the terminal, the
  desktop app, the board, the MCP tools, the JSON API and filters. `UTC` behind a time is
  gone. An MCP answer has the difference from UTC with it, such as
  `2026-12-21T17:00:00+01:00`, and the HTML report says whose clock it is on. The edit form
  of the desktop app shows `2026-12-21 17:00` where it had `2026-12-21T16:00:00Z`. See
  [Days and times are your own](https://github.com/dimitritholen/tasqx/blob/v0.20.0/docs/wiki/Dates-Reminders-and-Recurrence.md#days-and-times-are-your-own).
- **"Today" is the day on your own computer,** and so are "tomorrow", the weekdays and
  "late" (D377). At UTC+1, `due:tomorrow` typed just after midnight gave today. In New
  York it gave the day after tomorrow in the evening. This holds everywhere, also for
  repeating tasks, charts and reports. In `completed.after:`, `--since` and `--until` a
  date starts at your own midnight.
- **A repeating task keeps its time when the clock changes** for summer or winter: 09:00
  stays 09:00 (D382).
- **A deadline that you type as `00:00` or `23:59:59` is that time** (D382). It was taken
  for the whole day. One that is in your store already stays a whole day.

### Fixed

- **Two task files in one folder no longer share the settings of a connector** (D374).
  When you set up sync for one, the other could go on to sync with the place of the first,
  and mix the tasks of both. Now each setup writes settings of its own. If you wrote a
  connector, its settings folder is now another one for each task file. See
  [Several task files in one folder](https://github.com/dimitritholen/tasqx/blob/v0.20.0/docs/wiki/Syncing-Between-Machines.md#several-task-files-in-one-folder).
- **Windows: tasqx sends nothing to a daemon address that another user of the computer has
  taken** (D383). It says whose the address is and what to do. A daemon that cannot start
  because its address is taken says so, where it said "Access is denied".
- **`tasqx sync setup` in a script tries the passphrase on the copy that is there.** A
  wrong one changes nothing and exits with 2. It was taken, and only the next sync refused.
  For a copy that is still arriving, setup waits up to a minute, and then exits with 2 as
  well: run it again when the copy is there.
- **A sync or a setup that is short of memory no longer says that your passphrase is
  wrong.** Opening a snapshot takes 64 MiB. When the computer could not give that, tasqx
  told you to type the passphrase again, and automatic sync waited six hours. Now it says
  that there is not enough free memory, and automatic sync soon tries again.
  Nothing was lost: such a sync merged nothing from that snapshot.
- **A token count that you removed stays gone after a sync** (D375). It came back from the
  other computer.
- **`today` in `--since`, `completed.after:` and `from` of the JSON API is the start of
  today** (D377). It was the end, so `tasqx report --html --since today` was refused and
  `completed.after:today` found nothing. `--until today` counts today whole.
- **Desktop: a task that is due today, or at the end of a week, month or year, shows
  that day without a time.** At UTC+1 it read `tomorrow 00:59`. In the terminal, `due
  today` no longer has `23:59 UTC` behind it.
- **The board shows the time of a deadline that has one.**
- **The HTML report shows the due date of a task that was due before your first task was
  made.**
- **When automatic sync cannot go on after a `tasqx sync` by hand, that command says why.**
  It was silent, and automatic sync asked for the same sync again.
- **When automatic sync fails through a connector that is not `dir` or `r2`, the status no
  longer quotes the connector,** which could name a secret (D379). Run `tasqx sync` to see
  what it said.
- **Two programs that write `config.toml` at the same moment no longer lose the change of
  one** (D380).
- **Two tasqx commands that make a new store at the same moment both work.** One of them
  could fail at once with "the store is busy", and a daemon that was that one stopped.
- **Windows: `tasqx setup` and `tasqx work` refuse a client that is only a `.cmd` in a
  folder with a percent sign or a caret in its name,** before anything is claimed. They say
  to install it in another folder.
- **Desktop: the drawing of the Graph fits its box again** right after the task pane opens
  or closes.
- **Desktop, on Windows: the app no longer offers what you typed in a field before.**

## 0.19.0

tasqx can now sync by itself, and setting sync up takes a few keys: it finds your
OneDrive, Dropbox or iCloud Drive folder, and a second computer joins without
typing it all again. Several faults that could lose or bring back changes between
computers are gone. The desktop app has a screen for the proposals of your agents,
manages projects and edits memory documents. And tasqx points out tasks that were
started and then left. Your store needs no migration.

### Upgrading

- **Put 0.19.0 on every computer that syncs,** and do it first where the shared
  folder is in OneDrive (D352). 0.18.0 and older do not know the second copy that
  OneDrive makes when two computers sync at once, and can delete the changes in it
  from the folder. In any cloud folder they can delete changes of another computer
  that are still coming in (D361). Replace the connector, `tasqx-remote-dir` or
  `tasqx-remote-r2`, too: a part of the fix is in it. Homebrew and Scoop do that for
  you.
- **Restart `tasqx daemon` and your agent's session** after the upgrade, so that
  they run the new version. Update the desktop app and `tasqx` together: with an
  older daemon the app shows no urgency gauge and no burn-up.
- **Your store stays as it is.** 0.19.0 opens the store of 0.18.0 without a change to
  it. Computers with 0.18.0 and 0.19.0 can share one folder until all have the new
  version, apart from the two faults above.
- **0.18.0 can refuse to sync after you archive its default project on another
  computer** (D372). It says that `default_project` names an archived project. Nothing
  is lost. Run `tasqx sync` on a computer with 0.19.0, and then again on that one.
- **A project that an older sync opened again is archived again** by the first sync of
  0.19.0 (D372). If you do want it open, run `tasqx unarchive <project>`.
- **Automatic sync is off until you turn it on.** If you set sync up with 0.18.0 or
  older, also run `tasqx sync` once.
- **Going back to 0.18.0 works.** It opens the store, reads what 0.19.0 wrote, and
  syncs with the same folder. It does warn at every command about a setting that it
  does not know. So first run `tasqx config unset sync.automatic` and `tasqx config
  unset tasks.stalled_after`, if you set them.

### Added

- **Automatic sync** (D366): the daemon can run `tasqx sync` for you, 10 seconds
  after your last change and every 5 minutes for what your other computers sent.
  It is off until you turn it on: with `y` at the end of `sync setup` and `sync
  join`, or with `tasqx config set sync.automatic true`. It works only while
  `tasqx daemon` runs, and nothing starts that for you. A `tasqx sync` that
  you run goes first. `tasqx sync --status` shows when it last ran, what it did, and
  what to do when it fails; no other command says anything of it. See
  [Sync by itself](https://github.com/dimitritholen/tasqx/blob/v0.19.0/docs/wiki/Syncing-Between-Machines.md#sync-by-itself).
- **`tasqx sync setup` finds your cloud folder** (D352): it lists the OneDrive,
  Dropbox and iCloud Drive folders on this computer, and one key picks one.
  tasqx makes its own folder in it and shows the path first. For a new copy it
  proposes a passphrase of six random words, which you can replace, and which your
  terminal does not keep. Typing a path, R2, and `sync setup dir --set path=...`
  in a script work as before.
- **A second computer joins an existing sync with little typing** (D354). `tasqx
  sync setup` marks the cloud folder that has a tasqx copy, and one key joins it.
  For R2 there is a join code: setup shows it on the first computer, and `tasqx
  sync join <join-code>` on the other one fills in the account, the bucket and the
  rest. The code holds no secret. You type the R2 secret and the passphrase, and
  tasqx tries both before it saves anything. `tasqx sync join` shows the code
  again. A computer that already syncs is told where, and that the new place takes
  over, before it is asked for the passphrase.
- **tasqx points out active tasks without progress** (D359): when nothing happened
  to an active task for 24 hours, `list`, the dashboard and the desktop app mark it
  with `▷` and `stalled 3d`. `list`, `next` and `tasqx_next` name it and say how to
  finish it, stop it or go on. `tasqx list @stalled` shows them all. If another agent
  has claimed the task or started its clock, the line says who. tasqx never stops
  or closes a task by itself, and leaves its time alone. `tasks.stalled_after`
  sets another time, or `off`.
- **The desktop app has a triage inbox** (D353): the proposals agents filed,
  oldest first, with the tool that filed each and the task it was found on.
  Accept with `y`, decline with `x` and a reason, or mark a duplicate with `u`;
  the next proposal is then selected. **Triage** under Tasks opens it, and so do
  its tile on the dashboard and `g i`. See
  [Desktop app](https://github.com/dimitritholen/tasqx/blob/v0.19.0/docs/wiki/Desktop-App.md#triage).
- **The desktop app manages projects** (#106): add one, set the default, archive
  and unarchive, on the Projects screen. Before you archive, it says how many
  open tasks are left in the project and whether it is your default. **Show
  archived** lists the archived ones.
- **The desktop app edits memory documents and imports a folder of markdown**
  (D357). A document can be changed in the pane; when someone else changes it
  meanwhile, your text stays and nothing is written over. **Import files** takes a
  folder and says what was added, changed and skipped, **Refresh from files**
  reads changed files again, and **Stale references** lists the names a document
  uses that its repository no longer has. See
  [Desktop app](https://github.com/dimitritholen/tasqx/blob/v0.19.0/docs/wiki/Desktop-App.md#memory).
- **The JSON API answers a few more questions,** for programs that use it.
  `memory.import` takes a `path` and reads the folder itself, at most 2,000 files and
  64 MiB, and `memory.refresh` takes the `id` of one document (D357). `event.list`
  takes an `id`, to ask whether the log has one event (D366), and `statuses`, to say
  what each event made of its task (D369). `store.import` answers `log_before` and
  `log_after`, the last event before and after it. `core.capabilities` answers
  `urgency_full`, the urgency at which a gauge is full. MCP tools cannot pass a path.

### Changed

- **The history has only what a sync changed** (D366). Each `tasqx sync` and `tasqx
  import --merge` added a line for every task, project, note and document, also when
  nothing was new. So `undo` now also works after a sync that brought nothing. A link
  or a default project that a sync does bring in has a line now, and an open screen
  shows it.
- **The descriptions of the MCP tools no longer carry decision numbers** such as
  (D136) (D367). An agent could not look them up, and Codex and Gemini read the whole
  list on every prompt. The tools and what they take are the same.
- **Desktop: on Graph the wheel scrolls, and `Ctrl` with the wheel zooms**
  (#284). Every turn of the wheel over the drawing zoomed it, also when you only
  scrolled past. A pinch on a touchpad still zooms, and on a Mac so does `⌘` with
  the wheel.

### Fixed

- **Changes of two computers that synced to OneDrive at once are both kept**
  (D352). OneDrive then makes a second copy of the shared file, which sync did
  not know: the changes in it did not arrive, and a later sync could delete them
  from the folder.
- **A sync does not delete the changes of another computer while your cloud app is
  still bringing them** (D361). The changes can arrive before the file that points
  to them. tasqx now keeps such a file until it has seen it unused on seven later
  days, so the shared folder can be a little larger for a while.
- **A shared folder whose file `HEAD` is missing is no longer taken for an empty
  one** and written over (D352). A file named `history` that is not tasqx's is
  not written over either: setup and sync stop and ask you to move it.
- **Computers that were set up apart in one folder, each with its own passphrase, are
  told how to get out of it** (D354). Every sync stopped there. `tasqx sync` now gives
  the steps to bring all tasks together in a new folder. The old one stays as it is.
  See [Sync between machines](https://github.com/dimitritholen/tasqx/blob/v0.19.0/docs/wiki/Syncing-Between-Machines.md#when-setup-does-not-find-or-take-your-folder).
- **A project that you archived stays archived after a sync** (D372). `tasqx sync` and
  `tasqx import --merge` opened it again when the shared copy was from before that.
  Now the last thing somebody did counts, on whichever computer: archive it, bring it
  back, or make it the default.
- **`undo` of `done` on a repeating task stays undone after a sync** (D373). The next
  task that `undo` had removed came back from the shared copy or another computer. Now
  it goes there too, once that computer has 0.19.0, unless somebody has done something
  with it or edited the task it came from: then it stays, also here.
- **A link that you removed does not come back from another computer** (D366) when it
  went from or to a project that you had made on both.
- **`tasqx sync` names every number that changed, not only those of tasks**
  (D355). A quick note that got another number is named by its first words, in
  `import` too. When you finished one repeating task on two computers, `sync`
  says which of the two numbers is gone and which one to use. With `--json` they
  are in `notes_renumbered` and `deduplicated`, two keys that are there only
  when there is something to say. `sync --status` and `config edit` show them
  too.
- **A second try no longer erases what a failed sync changed** (D355). The status
  named the numbers of a sync that failed or was stopped, until the next one
  changed a number too. Now it names those of both.
- **Two computers that sync to one Windows folder at the same moment no longer
  stop each other** (#280). A sync that came just as another one finished could
  fail with "Access is denied" on the folder's lock. It now tries again for a
  second.
- **An empty file no longer empties its memory document** (D357). `tasqx memory
  import --refresh`, and the refresh when an agent session starts, replaced the
  text of a document with nothing when its file was empty at that moment. Now the
  document stays as it was and the file is named. `memory.refresh` lists such
  files under `failed`.
- **A slow disk or network share no longer holds up everybody** (D370). While
  `memory import` or its `--refresh` waited for the file a document came from,
  every other command and agent that uses the daemon waited too. Now only that one
  call waits. A document that someone changes meanwhile is not written over: a
  refresh does the others and names it under `failed`, and an import is refused
  with `conflict`.
- **A command that reaches the daemon just as it stops is told so** (D371). It
  got a closed connection that did not say whether its change was saved, and
  waited up to half a minute for that when the daemon was still finishing other
  work. Now it hears at once that the daemon is shutting down and that nothing was
  applied. On Linux and macOS, a daemon that stops no longer removes the socket of
  one that was started right after it.
- **`next` takes a project whose name has a space or a quote in it** (#293), in
  `task.next` and `tasqx_next`. It looked for a project named by the first word
  and refused. The `tasqx list` command that `archive` and `unarchive` print
  quotes such a name too.
- **`undo` of a stop gives the clock back its exact start** (#294). It was
  rounded to the second.
- **`tasqx unarchive` no longer says that every open task is back in `next`**
  (#274). It says that they count again in the working list, as their dates allow.
- **`tasqx import FILE` reads a file that starts with a UTF-8 byte order mark**
  (#267), which Windows PowerShell 5.1 writes. `tasqx mcp serve` takes one in front
  of its first line too.
- **A title with a mark that turns the direction of text no longer reorders the
  line it is printed in** (#290), in the terminal, the dashboard and the HTML
  report. Right-to-left text keeps its letters and their order.
- **`--json` no longer prints control characters from your own text raw** (#258).
  A title with U+007F or U+0080 to U+009F in it could give your terminal commands.
  They are now `\u` escapes, in `tasqx api` and `tasqx export` too, and the JSON
  reads back as the same text.
- **A terminal without Unicode shows your own text as you typed it** (#262). A
  `·` in the name of who claimed a task, a `—` in the title of what blocks it and a
  `•` in a memory doc's preview became a `-`. The dashboard and `pick` also no
  longer go back to an old place in an open task when a refresh changed its text.
- **`tasqx work` cleans up after one that was killed** (#253). Its brief and the
  list of Codex sessions stayed in the temp folder. The next `tasqx work` removes
  them, once the agent of that run has ended too. It leaves what 0.18.0 and older
  left there, in files that begin with `tasqx-work-`. The claim and the clock stay:
  [Several agents](https://github.com/dimitritholen/tasqx/blob/v0.19.0/docs/wiki/Several-Agents.md#when-tasqx-itself-was-ended) says
  how to give the task back.
- **Desktop: Done, Start, Stop, Reopen and Cancel do not land on a task that
  changed since you saw it** (D368). When someone else claimed, finished or stopped it
  meanwhile, the app changes nothing and says what happened, such as `Not marked done:
  builder-2 has claimed it.` It showed revision numbers and a `tasqx show` command.
  Cancel is also refused when the clock started or stopped. A new note, date or title
  does not stop Done. You see the refusal also while the task's pane is closed or you
  are editing the task.
- **Desktop: without the daemon, each screen says how old it is** (D363). The offline
  notice says when the screen was last read, instead of `planned · #127`. A screen,
  task or memory result that was not read yet says that, and loads by itself once
  tasqx is back; it showed an empty list, zeros, or a skeleton without end. A new
  filter, sort, page or search says that it applies later. Every button that changes
  something is off, and what you were typing stays. A screen reader hears once that
  the app is offline and once that it is back.
- **Desktop: the Graph can be read and used in more places.** The label of a selected
  node is no longer light text on a white box in the dark theme (#305). The drawing
  scrolls with its box, and stays in reach in a small window (#255). A click on the
  empty canvas or `Esc` clears the selection, and the graph then shows what changed
  meanwhile (#256): before, one click on a node made every later change wait for
  **Show the changes**.
- **Desktop: a task that an agent cancelled, and whose cancel was undone, is drawn
  right on the days between** (D369), in the burn-up and under Open on the dashboard.
- **Desktop: "Show older" and "Load more" keep what they loaded** (#270), also when a
  change elsewhere makes the app read again and that read fails.
- **The desktop app no longer starts dark in the light theme** (#304). The window
  was dark for a moment, and then faded to light.
- **Desktop: text typed for another store names that store by its folder and file**
  (#254), in the notice and in the question when you close the window. The whole path
  shows under the pointer and on keyboard focus.

## 0.18.0

The desktop app has a new design, and in its task pane you can now also cancel a
task, change its tags, checks and links, and correct its annotations. The
dashboard in the terminal gives its full width to your tasks and has new charts.
`tasqx sync` names every task that it gives another number. The documentation is
a new site with a page for each command and a search. Your store needs no
migration. A few changes can be noticed by scripts and agents, so read the first
two sections before you upgrade.

### Upgrading

- **Your store keeps its schema.** The first command that opens it writes one
  thing, a random id for the store (D336). On a read-only file, or while another
  process is writing, the command runs as usual and a later one writes the id.
- **Restart `tasqx daemon` and your agent's session** after the upgrade, so that
  they run the new version.
- **Going back to 0.17.0 works.** It opens the store, reads what 0.18.0 wrote,
  and syncs with the same folder. Computers with 0.17.0 and 0.18.0 can also share
  that folder. A sync by 0.17.0 removes the list of renumbered tasks that `tasqx
  sync --status` shows. The tasks keep their numbers.
- **The old MCP tool names still work.** 0.17.0 said that this release would
  remove them, but it does not. They stay deprecated: use the new names, which are
  in the tables under 0.17.0.

### Breaking changes

- **MCP: an annotation cannot be replaced by only its own beginning** (D332). Such a
  body is most often a long annotation that was read cut, and it erased the rest.
  It is now refused, as it already was for notes and docs. Pass `replace_body:
  true` when you mean it. Notes take that now too.
- **MCP: `"project": null` no longer clears a memory doc's project** in
  `tasqx_memory` (D325). Send `"project": ""`. The older `tasqx_update_memory` and
  the JSON API are unchanged.
- **MCP: `tasqx_modify_task` can read a `null` in `set` as "not used"** (D325). A
  `null` still clears a field, but not when `set` names every field. Then
  `nulls_hint` lists the fields that kept their value.
- **MCP: a long `list_projects` or `tasqx_report` no longer comes in one answer**
  (D325, D332). Both stay inside the response budget, where they could be several
  times the limit a client accepts. `tasqx_browse` `list_projects` takes `limit`
  and `offset` and answers `total` and `next_offset`: read on until `next_offset`
  is null. A report keeps the groups that fit, names the others in
  `omitted_groups`, and says how to read them. The CLI and the JSON API still
  answer everything. `project.list` takes the same `limit` and `offset`.
- **A second `sync` or `sync setup` can stop with exit 5** (D337). Two at once on
  one store, or beside a disconnect, used to run through each other. Now the
  second waits up to 5 seconds, or up to 10 when another store in the same folder
  uses the same connector, and then stops with nothing changed.
- **The text output of a few commands changed** (D345). `init`, `use`, `archive`
  and `unarchive` answer in one line, such as `work   created, now your default
  project`, where the name stood on a line of its own. `done` no longer prints the
  note about token counts. `--json` is the same.

### Added

- **The desktop app's task pane does more** (D329). You can cancel a task, add and
  remove tags, pass or fail a check with evidence, add a link, and remove blockers
  and links. An annotation can be edited, moved to another task or removed. A removal
  asks first and says what goes. Something that was changed elsewhere since you
  read it is not written over, and text you typed stays when you look at another
  task.
- **Closing the desktop app asks first when something could be lost** (D336): text
  you did not save, a change still being sent, or one that got no answer. With
  none of these the window closes at once.
- **Every release carries installers for the desktop app** (D334): Windows,
  macOS on Apple silicon, and Linux, each with a `.sha256`. They are not signed,
  so your system warns about them. The page
  [Desktop app](https://github.com/dimitritholen/tasqx/blob/v0.18.0/docs/wiki/Desktop-App.md#get-the-installer)
  says which file to take and how to go past the warning. The app needs the tasqx
  CLI with `tasqx daemon` running.
- **`tasqx sync` names every task that got another number on this machine**
  (D349): the old number, the title and the new number, as `import --merge`
  does. `sync --status` keeps the last ones, `--json` lists them all, and
  "sync now" in `config edit` shows them too.
- **The dashboard has an ACTIVITY panel** (D318): tasks done per day as a
  calendar heatmap, beside PROJECTS on a wide window and on `7` on a narrow
  one. If you set `dashboard.panels` yourself, add `activity` to see it.
- **`every monday` is a repeat rule** (D346), as the help of `tasqx modify` already
  said. It takes one or more days, short or in full, such as `every mon,wed,fri`,
  and is the same rule as `weekly on mon,wed,fri`, which is how it is shown.
- **The documentation is a new site** (D335), at the same address and in
  `tasqx docs`. A sidebar lists every page, each command and each JSON API method
  has a page, and the search covers all text and says where each result is.
  Screens fit a phone. Links to the old pages still work. It is still one file
  that works offline. The home page plays the first four commands.
- **`tasqx mcp selftest` smoke-tests the MCP server against what is known of
  your AI client** (D331). It works one task through the server on a temporary
  store, and says per client (Claude Code, Codex, Gemini CLI, Cursor) whether it
  would reject a tool, whether the instructions are expected to reach the model,
  and how large the tool list is. Where no source says, it answers `unknown`.
  It works offline and does not touch your store. `--client` picks one client,
  `--json` adds the source of every rule, and the exit code is 1 when a client
  fails.
- **`memory.rulings`: the standing rulings for any client** (D332). Until now
  only an MCP session was handed them. The JSON API method takes the caller's
  directory, and optionally a task and a byte limit, and answers the same text
  the MCP handshake carries. `tasqx mcp instructions` now reads through a
  running daemon like every other read, and accepts `--socket`.
- **`event.list` takes `ops`** (D339): only events of these operations, such as
  `["done", "reopen"]`. The burndown reads its closes and reopens this way, so
  tags and notes no longer take up its page.
- **`note.remove`, `annotation.remove` and `check.remove` take an optional
  `expected_rev`** (D322, D329), as `note.update` does. The MCP remove tool takes
  it too. Something changed since you read it is a `conflict` and stays.
- **`core.capabilities` answers `store_id`** (D336), a random id that belongs to
  the store. An export does not carry it.

### Changed

- **The desktop app has a new design** (D307), dark and light. The sidebar counts
  your open tasks and shows what is running, and the bar at the bottom shows the
  keys you can use. The task pane starts closed: Enter or `i` opens it. The task
  list leaves out columns in a small window, so it no longer scrolls sideways.
  Without a daemon the app is read-only and says so.
- **The desktop app's dashboard and Charts are new** (D328). They show what is
  done, late and blocked, and follow what changes elsewhere. A figure opens the
  tasks it counts. Recent activity names a task by its number, and that opens the
  task.
- **The dashboard's task list has the full width** (D313). In a wide window your
  projects and the charts stand under it. In a narrow one a single panel fills the
  screen, and a number key or Tab shows another.
- **The selected task shows its whole title** (D312), on the dashboard, in `pick`
  and in `tasqx work`, with its urgency, estimate, tags and deadline under it. The
  other tasks take one line each, with the running time, `blocked`, `overdue` or
  the deadline at the right. The time of a running task is that of this run, not of
  all its runs together.
- **The dashboard's charts are redrawn** (D318). The burndown is a line over a
  round axis with dates, and shows scope beside open work. PULSE is three
  figures, each with its days as a small chart. PULSE and the header count what
  got done over UTC days; `--json` keeps the last 168 hours. PROJECTS and
  EFFORT compare projects with a bar each. EFFORT's bar and value are now the
  estimate left; they were the larger of that and the time tracked. In a wide
  window a long task list gives up a few rows, so that the charts stay readable.
  `chart.*` and `heat.*` are new theme roles.
- **`enter` opens a task under its own row** (D341), on the dashboard and in
  `pick`. It used to cover the list with a card. Now the task keeps its place,
  with its status, project, deadline, estimate and latest annotation under it
  and the rest by scrolling, and Esc puts the list back as it was. While a task
  is open the keys are the same on both screens.
- **`p` on the dashboard opens `pick` on the task you were on** (D342), when it
  is in that list, and otherwise says which task is not. A project with nothing
  to pick opens an empty list instead of doing nothing. Leaving brings the
  dashboard back as it was, its order included; a start comes back with the
  cursor on the running task. `s start` stands on the key bar only on a task
  that can start, as the task reads when you open it: one done or claimed
  elsewhere since the list was read is not offered. `tasqx --json pick` names
  the started task by the number it has now.
- **A search says whether you are typing it or have applied it** (D320). In
  `pick`, `memory list` and `notes`, a search you keep now reads `filter
  applied · 5 of 14` on the header, where only a missing caret told it from one
  you were typing. In all three, a search that matches nothing shows what you
  typed and the keys that undo it, and taking it back returns to the item you
  were on instead of the first row. With a filter applied the key bar says
  `/ edit`, and `esc clear` stays in a narrow window. In `pick` it says `enter
  read`.
- **`tasqx work` says that Enter launches before you press it** (D320). Its
  chooser is titled `work`, with `CHOOSE A TASK TO LAUNCH` over the tasks. It
  used to carry `pick`'s name and heading.
- **Holding Enter down no longer launches an agent** (D320). In `tasqx work`,
  `/ferry` and an Enter held a moment too long applied the search and then
  launched on the best match. Now the key has to be let go and pressed again. On
  a terminal that does not report when a key is let go, wait a second in between.
- **The notes browser previews the selected note and opens it in place**
  (D322). The other notes stay one line each. `x` asks its question next to
  the note, only a plain `y` pressed after the question was on screen removes,
  not one held down, and `Kept note #N.` says so when you keep it.
- **The memory browser previews the selected document at every width** (D322):
  under its title, or beside the list from 96 columns up. An open document
  keeps its step numbers, nesting and checkboxes, heading levels look
  different from each other, long lines wrap instead of being cut, and the
  source, full ID and creation date come after the text.
- **`tasqx config edit` says things where you act on them** (D323). The help
  of a setting stands under it instead of in the footer. While you try a theme
  only the candidate has the cursor, and the saved one is marked `current`.
  Choosing a connector says what it is for, the connect form explains the field
  you are in, and the disconnect question names the folder or bucket and says
  what is removed, what stays on this machine and that the remote is not
  touched. The key strip offers only the sync keys that can do something.
- **A refused connect in `config edit` clears the secret fields** and keeps the
  others (D323). The message and the cursor go to the field it is about.
- **`tasqx setup` says what an item does before it writes anything** (D326). The
  row under the cursor names what Enter does with it, the access it grants (write
  access, for the MCP server) and where it goes. A line above the keys counts
  what is checked and how much of it replaces something of yours. Enter with
  nothing checked now stays on the screen. If a checked item changed on disk in
  the meantime, Enter writes nothing, shows the new state and asks again.
- **`tasqx watch` shows a compact queue** (D321): whole titles where they fit,
  the running clock, `blocked`, `! overdue` or the deadline at the right, which
  part of a long queue is on screen, whether the view is live, and how to
  leave. A queue over several projects names each task's project from 120
  columns, or narrower when every title fits beside it. The gauge and tags are
  in `tasqx list`. Its piped output is unchanged.
- **`tasqx watch` follows a resized window and no longer flickers** (D321). It
  kept the width it started with, so a narrowed pane folded its rows, and it
  cleared the screen before every repaint.
- **`tasqx watch` keeps up with the clock and gives the terminal back** (D321).
  It reads the queue again every minute, so a filter such as
  `due.before:tomorrow` is right after midnight. A daemon that goes away during
  the first read is waited for. A failed write no longer leaves the shell
  in the alternate screen with a hidden cursor.
- **An MCP session starts without waiting for a write** (D314). Documents that
  changed on disk are read again at the first tool or prompt call, not in the
  handshake, so the line about it is now in the `session` prompt and no longer in
  the instructions. A server that was started outside a git checkout asks the
  client for its folder, so that the session gets the right project.
- **`--help` and usage errors say `tasqx` on Windows too**, not `tasqx.exe`, as
  the guide and the wiki do. The Windows build's `tasqx docs` no longer shows a
  doubled space where a command wraps in the source of a page.
- **The text of the documentation is rewritten** (D335) in shorter, plainer
  sentences. Its commands, options and samples were checked against the
  program. [First tasks](https://github.com/dimitritholen/tasqx/blob/v0.18.0/docs/wiki/First-Tasks.md)
  is new, to follow from top to bottom.
- **The Desktop app page shows the app** (D335): pictures of the dashboard, the
  charts and the task pane, light or dark with your system, and what each
  screen and key does.

### Fixed

- **A refresh can no longer change which note a removal takes** (D322). The
  notes browser held a row number while it asked, so a list read again under
  the question could put another note there. It now holds the note.
- **A note is removed only by an answer to a question you could see** (D322).
  Keys typed before the question was on screen are dropped, and the question
  can no longer be hidden in a small window. A note whose text or revision
  changed since you read it is kept.
- **The terminal screens have their colours in Windows Terminal** (D317). A
  Windows console was taken for one with 16 colours, so most of the dashboard was
  grey. In the slate themes projects and tags now have a colour of their own, and
  a task row shows its priority letter. The grey text of `nord`, `gruvbox`,
  `dracula` and `solarized` is lighter, so that it can be read on a dark terminal.
- **`tasqx work` could not start a Codex that npm installed as `codex.cmd`**
  on Windows (D347): its start context held newlines, which a batch file cannot
  take. Through a `.cmd` the context now goes as plain ASCII that `cmd.exe`
  leaves alone, so a task title with quotes, `%` or `&` arrives as written. A
  context too long for the command line, as most briefs are for `cmd.exe`, is
  replaced by its opening and the instruction to read the context file first.
  That file is as private as your temp folder: 0600 on Unix, and on Windows the
  rights of `%TEMP%`, which are your own unless you point `TEMP` elsewhere.
- **The desktop app no longer waits for ever for an answer** (D328). A request
  fails after 30 seconds, a report after 10 minutes. When a change got no answer,
  the app says to check first whether it was saved, because sending it again could
  make a second copy.
- **The desktop app's Projects counts, Memory, Graph and Reports follow what
  happens elsewhere** (D350). They showed what they had read until you pressed
  `r` or came back, so what an agent wrote never appeared. Focus, search text and
  the open document stay as they are. While you move the graph or have something
  selected in it, a notice says that it has changed, with a button to show it.
- **A slow answer in the desktop app no longer replaces the note you opened
  since** (D350). Archive or promote put back the note it was about, and "Load
  more" was lost when the list was read again meanwhile.
- **Two windows of the desktop app no longer lose each other's saved Graph
  views** (D350). A save wrote the whole list as that window knew it. A damaged
  file of saved views never takes the place of an earlier backup any more, and a
  save that finds one shows where the backup is.
- **The burndown shows imported tasks as open until they were completed** (D339).
  A finished task that was imported without its history was open on no day, and
  looked like work that arrived and was done on one. The dashboard,
  `tasqx chart burndown` and the HTML report now use its completion date, and
  read an `undo` that reopened or closed a task as such.
- **`memory list` with a filter that keeps nothing says so.** `--standing`,
  `--project`, `--include-unscoped` and `--unscoped-only` printed "No memory
  docs yet" over a store that had documents. The line now names what is missing
  and how to make one, also in the memory browser with `--project`.
- **`memory import` on Windows stored `//?/C:/notes/a.md`** for a folder outside
  the current one and outside a git checkout (D340). It is now `C:/notes/a.md`,
  or `//server/share/a.md` on a network share. A document stored under the
  old spelling is the same document: importing the folder again updates it
  instead of adding a second one, and keeps its source as it is until the file
  changes.
- **A held Enter no longer answers `tasqx work`'s agent question** (D344). The
  Enter that launched from the chooser chose the first agent before the question
  could be read. Keys typed before the question are now dropped, and an
  Enter in the first second after it does not count.
- **`tasqx work` no longer finds an agent in the current directory** (D343)
  through an empty entry in `PATH`, such as a project's own `claude.cmd`. On
  Windows it refuses, as `tasqx setup` does, an agent npm installed in a folder
  with percent signs that `cmd.exe` may expand.
- **A disconnect during a sync could leave the store connected without its
  passphrase** (D337). A sync, a setup and a disconnect of one store no longer run
  at once. A setup that fails, or is stopped halfway, leaves the connection you had
  working: the next sync puts it back. Setting up on another folder or bucket no
  longer keeps the old one's last sync.
- **A sync connector no longer goes on after tasqx was killed**, on Windows and
  Linux (D337, D351). When Windows does not let tasqx hold on to a connector, the
  sync stops with an error.
- **`pick` and `tasqx work` act on the task they showed, or on none** (D320).
  They went by its number, which can pass to another task while the screen is
  open. A task that is gone is now reported, and nothing is started. The
  commands `tasqx work` prints when it cannot clean up name the task by UUID.
- **AltGr characters can be typed in a screen's search on Windows** (D320), such
  as `@`, `\` and `{` on many European layouts.
- **A long search in Arabic or Chinese no longer hides the count** (D320) on a
  narrow window, or breaks the screen.
- **`config edit` ran a long `dashboard.panels` into its source**
  (`effortconfig.toml`), and showed a new value for a setting whose write had
  failed (D323). A sync file that cannot be read is now reported as that, not
  as "not set up", and characters typed with AltGr reach the connect form.
- **`config edit` could disconnect sync without a fresh answer** (D323): `dY`
  typed ahead or during a sync counted, and so did Ctrl+Y and a `y` held down
  since before the question. It is now answered only by `y` or `Y` pressed after
  all of it was on screen. A disconnect that cannot remove one of its files
  says which is left, and `d` finishes it.
- **A theme file that does not parse could be chosen** and was saved while
  another theme was drawn (D323). `config edit`, `config set` and `theme set`
  now refuse it with the reason.
- **Pasting into the connect form ran its line breaks and tabs as keys**
  (D323). Pasted text goes into the field you are in, and is refused when it
  has a line break, a tab or another control character in it. On Windows a
  paste of nothing but one of those still acts as the key.
- **An error from a sync connector could repeat a secret you typed** or send
  control characters to the terminal, in `config edit`, `sync setup` and
  `--json` (D323). Both are removed.
- **The connector list offered files that cannot be run**: on Windows a
  `tasqx-remote-*` file without `.exe`, and anywhere one with an invalid name.
- **Two notes could swap places when the system clock stepped back** a few
  milliseconds between them (D338), so `2` named the first one in
  `annotation.move`, `annotation.update` and `annotation.remove`. What one
  process writes now keeps its order when the clock steps back by up to a
  second. After a larger correction, new ids follow the clock again.
- **An MCP tool's echo or refusal stays inside the response budget** (D332). A
  write that echoes a very long name, note or checklist leaves that field out
  of its answer, names it and gives the call that returns it. An error that
  quotes a very long argument is cut in the middle. What is stored is whole.
- **MCP tools accept `null` for a property a call does not use** (D325). A
  host that converts the tool schemas for OpenAI strict mode sends every
  property, with `null` for the unused ones. On the tools that hold several
  actions nearly every such call was refused. The schemas themselves are
  unchanged and are not strict ones.
- **`tasqx setup --home DIR` writes user config under `DIR` only** (D316). On
  Windows, `codex mcp add` wrote the registration to your real
  `~/.codex/config.toml`, because Codex there does not take its home from the
  environment setup gave it. On every platform, an inherited
  `CLAUDE_CONFIG_DIR` or `GEMINI_CLI_HOME` sent Claude Code or Gemini to the
  config it named, and Gemini could migrate the settings of the directory you
  ran setup in. Each tool is now pointed at `DIR` and started there. Links
  inside `DIR` are followed. Setup without `--home` behaves as before.
- **Refused check references name `check` or `id`**, the arguments the tools
  take, not the older `check_id` and `position`.
- **A command the daemon refuses because it already serves 64 clients says so**
  (D327). The daemon closed the connection right after writing the reason, so
  the command could fail with a broken pipe on Linux or an invalid argument on
  macOS instead. On Windows a command that sent a long text waited 30 seconds
  and then reported that the daemon did not answer.
- **`tasqx setup` finds clients installed through npm on Windows** (D326). npm
  installs `claude`, `codex` and `gemini` as `.cmd` files, and setup looked only
  for an `.exe`, so it said no agent tool was found. An `.exe` on `PATH` still
  comes first. Setup refuses such a file when its path has two or more percent
  signs, or when the `--home` path has no drive letter, such as a network share.
- **`tasqx setup` no longer calls a config it cannot read "not installed"**
  (D326). Such an item is `unreadable`, and setup leaves it alone, also with
  `--force`. Comments in Gemini's `settings.json` are accepted, and
  `CLAUDE_CONFIG_DIR` and `GEMINI_CLI_HOME` are followed when you give no
  `--home`.
- **`tasqx setup` reports a registration that did not arrive** (D326). It reads
  the client's config back after `mcp add` and fails when the server is not
  there within 2 seconds. If a replacement fails, it says whether your old
  registration is gone.
- **`tasqx setup` no longer offers a client from the current directory** through an
  empty entry in `PATH` (D326).
- **What `tasqx undo` says to run instead now runs as it stands.** For a change
  it does not take back it could name `tasqx api link.remove {id}`, which
  `tasqx api` refuses. It now names a command, with the task's number, the id
  and the claim's holder filled in, or a whole `echo '{…}' | tasqx api` line
  that works in bash and in PowerShell.
- **`tasqx dashboard -h` names the panels `--panels` takes**: tasks, projects,
  burndown and tokens. It listed eight, five of them from an older screen.
- **`echo '{…}' | tasqx api` works in a Windows PowerShell set to UTF-8.** After
  `chcp 65001` it puts a byte order mark in front of what it pipes, and
  `tasqx api` called the request malformed. `import -` failed the same way, and
  a note piped into `tasqx annotate` kept the mark in its text.
- **The help and the messages no longer show internal decision numbers.** Every
  `tasqx <command> -h` and every refusal could end in `(D236)` or `DESIGN.md`,
  which say nothing outside the project.
- **A terminal without Unicode no longer gets characters it cannot show**, such
  as `·` and `…`, on the full-screen views.

## 0.17.0

Sixteen MCP tools grouped by effect in place of forty-three one-verb tools,
with the old names kept as aliases for this release. The default theme is now
slate. The store's schema moves from 1 to 2, and the migration runs once, in
one transaction.

### Upgrading

- **Your store migrates once, the first time 0.17.0 opens it.** Schema 2 adds
  the `annotations(task_id, id)` index and records the schema version in the
  file (D269, D308). The whole migration and the version stamp commit in one
  transaction: if it fails, nothing changes, and the next open runs it again.
  After that an open checks the stamp and skips the migration, so a read no
  longer waits behind another process's write. Going back to 0.16.0 still
  opens the store: 0.16.0 ignores the stamp and only adds back its older index,
  which 0.17.0 then leaves in place.
- **The old MCP tool names stay as aliases for this one release.** They are
  removed in the next release. Move a prompt, hook or script to the new names
  using the tables under Changed. Under `tasqx mcp serve --legacy-tools` each
  old name is listed, and its description names its replacement.
- **The default theme is now `slate`.** To keep the old colours, set
  `tasqx config set theme.name nord` (more under Changed).
- **`retro` is installed for Claude Code only.** Delete a Codex or Gemini copy
  that an earlier setup installed (more under Changed).

### Added

- **`tasqx history <ref>`** (D262, #52) reads one task's events, newest first:
  when, what changed and who did it. `--limit N` sets the page, and `--json`
  prints the `event.list` result unchanged. It reads `event.list`, so it adds
  no API method or MCP tool.
- **`?` opens a full-frame help** on the dashboard, pick, the memory and notes
  browsers, `config edit` and `setup` (D302). It is drawn from the same key
  tables as the key strip, so the help and the strip list the same keys. Any
  key closes a help that fits the window. When it does not fit, `j`/`k` scroll
  it and `q` closes it.
- **`memory.get` reads a long doc in slices** (D305). It takes optional
  `max_body_bytes` and `body_offset`, and marks a cut with `body_truncated`,
  `body_bytes` and `next_body_offset`. With neither key it answers the doc
  whole, as before. Over MCP, `tasqx_browse` `get_memory` cuts the body to the
  response budget by default and names the offset that reads on, where an
  imported `DESIGN.md` used to arrive as a single 1.3 MB answer.
- **The handshake as an MCP prompt** (D306, #21). Some MCP hosts never show the
  agent the `instructions` that `initialize` sends, so the agent missed both the
  workflow and your standing rulings. `tasqx mcp serve` now also offers one prompt,
  `session`, through `prompts/list` and `prompts/get`. Its text is the string
  `tasqx mcp instructions` prints, apart from the doc-freshness line: the prompt
  repeats the line the session opened with, while the CLI only dry-runs the
  refresh. In Claude Code it is
  `/mcp__tasqx__session`. The prompt adds nothing to `tools/list`.
- **`slate-light`**, a light built-in for a light terminal (D301, task #34).
  Every text role reads at 4.5:1 or better on its own ground and on plain
  white, and a test holds every built-in that paints its ground to that.
  `config edit` previews it like any other theme.
- **A theme role can set `bg`** (D301), by hex or by palette anchor. The five
  `surface.*` roles (`surface.canvas`, `surface.selected`, `surface.context`,
  `surface.keys`, `surface.key`) are what a full-screen view paints with, and
  a theme file can override them like any other role. `theme show` names a
  role's background in its COLOUR column and as `bg` in its JSON.
- **A painted theme keeps its contrast on 256 and 16 colours** (D301): where
  the nearest colour would read under 4.5:1 on its ground, the words take the
  nearest that does not, and the full-screen views send the 16 basic colours
  as basic SGR codes, which every terminal reads.

### Changed

- **`retro` is installed for Claude Code only** (D310, #28). The retro skill
  hands its review to a Claude Code subagent and names `/retro` and hooks, none
  of which exist in Codex or Gemini. `tasqx setup` no longer offers
  `codex:retro` or `gemini:retro`, and the `tasqx-workflow` skill no longer
  names `CLAUDE.md`. A copy that an earlier setup installed stays on disk; delete
  `~/.codex/skills/retro` or `~/.gemini/skills/retro` if you have one.
- **Sixteen MCP tools instead of forty-three** (D291, #24). Tools are grouped by
  object and by effect: a read tool never writes, and every permanent delete is
  `tasqx_remove`. A tool with several actions takes `action`. `tools/list` drops
  from 46,202 to 24,353 bytes. `tasqx_start_task` claims and starts in one call,
  and `tasqx_add_task` and `tasqx_complete_task` take an `annotation`, written in
  the same transaction. `tasqx mcp serve --tools core` lists ten tools.
- **The old tool names still answer, for this one release**, with the
  exceptions listed below. The next release removes them. They are listed only
  under `tasqx mcp serve --legacy-tools`. Each description names its
  replacement:

  | Old tool | Now |
  |---|---|
  | `brief_task` | `get_task` with `brief: true` |
  | `start_timer` | `start_task` |
  | `claim_task` + `start_timer` | `start_task` with `claim: true` |
  | `stop_timer`, `claim_task`, `release_task`, `adjust_tracked`, `add_tokens` | `work` with `action` `stop`, `claim`, `release`, `adjust_tracked`, `add_tokens` |
  | `summary`, `outcomes` | `report` with `action` |
  | `list_memory`, `get_memory`, `list_notes`, `get_note`, `list_projects` | `browse` with `action` |
  | `modify_task` | `modify_task` with `action: "set"` (the default) |
  | `cancel_task`, `reopen_task`, `tag_task`, `add_check`, `set_check`, `add_dependency` | `modify_task` with `action` `cancel`, `reopen`, `tag`, `add_check`, `set_check`, `depend` |
  | `triage_task` | `modify_task` with `action` `accept`, `decline` or `duplicate` |
  | `annotate_task`, `update_annotation`, `move_annotation` | `annotate_task` with `action` `add`, `update`, `move` |
  | `add_memory`, `update_memory` | `memory` with `action` |
  | `add_note`, `update_note`, `promote_note` | `note` with `action` |
  | `create_project` | `project` |
  | `remove_memory`, `remove_note`, `remove_annotation`, `remove_check`, `remove_dependency`, `untag_task` | `remove` with `object` `memory`, `note`, `annotation`, `check`, `dependency`, `tag` |

  All names carry the `tasqx_` prefix.
- **Keys that moved under a tool's new name**:

  | Tool and action | Earlier key | Now |
  |---|---|---|
  | `modify_task` `set_check` | `check_id` or `position` | `check`: an id, or a 1-based index in `get_task`'s `checks` as a string |
  | `add_task` | `estimate`, `scheduled`, `wait`, `remind`, `recurrence`, `status`, `budget_tokens`, `discovered_from` | the same keys inside `set` (flat still accepted) |
  | `complete_task` | `input_tokens` … `total_tokens`, `model`, `tool` | the same keys inside `tokens` (flat still accepted) |
  | `complete_task` | `checks_passed` ids | ids, or 1-based indexes in `get_task`'s `checks` as strings |
  | `modify_task` `set` | `set: {due: null}` | `clear: ["due"]` (null still accepted) |
  | `memory` `update` | `project: null` | `project: ""` (null still accepted) |
  | `remove` `annotation` | `annotation_id` | `id`, the stable id; a position is refused |
  | `remove` `check` | `check_id` or `position` | `id`, the stable id; a position is refused, so a retry never removes a second check |
  | `remove` `dependency` | `depends_on` | `id` |
  | `remove` `memory`, `note` | `id` | `id` |

- **What the earlier names now answer differently.** Their results are the
  same, with these exceptions:
  - A `ref`, `of`, `to` or `depends_on` is listed as a string; a number is still
    accepted.
  - `tasqx_update_memory` still refuses `project: ""`; only the new `tasqx_memory`
    `update` reads it as a clear.
  - `tasqx_adjust_tracked` is hinted destructive, and `tasqx_remove_check` and
    `tasqx_remove_annotation` are no longer hinted idempotent, because a retry by
    position removes the next row.
  - A paged read is cut to the response budget even when the call names a
    `limit` (below).
  - Under `--legacy-tools`, a shared name such as `tasqx_add_task` lists its
    earlier flat keys beside the new ones.
- **Plainer tool schemas** (D292, #23). No tool schema uses a type array, a
  `null` type, `oneOf` or a property-less object. A `ref` is a string, and
  `tasqx_memory` `update` clears `project` with `""`.
- **One pagination contract** (D292, #26). Paged reads take `limit` and `offset`
  and answer `count`, `total` and `next_offset`. `memory.search` gains `offset`
  and `next_offset` (additive), and a `limit: 0` page answers `next_offset`
  null. Over MCP, every paged read (`tasqx_list_tasks`, `tasqx_search_memory`,
  and `tasqx_browse`'s `list_memory` and `list_notes`) is cut to the response
  budget, even with an explicit `limit`, and `next_offset` names the rest. A
  single row over the budget is refused with `response_too_large`, naming the
  `fields` or `max_body_bytes` that make it fit.
- **The default theme is now `slate`** (D301, tasks #64 and #34). Dark slate
  and mint, from the approved terminal study: full-screen views paint their
  own ground, a mint band under the selected row and a dark key strip. The old
  default is still there by name. To keep it, set `--theme nord`,
  `TASQX_THEME=nord`, or `[theme] name = "nord"` in `config.toml`
  (`tasqx config set theme.name nord`). A config or environment that already
  names a theme is untouched, and so is a theme file: one without `extends`
  still extends `nord`.
- **Schema 2, stamped in the file** (D269, D308). See Upgrading. A store at
  the current version opens without taking the write lock.
- **A busy store is a retryable `conflict`** (D269). When another process
  holds the write lock, a command that must write exits 5 with
  `data.retryable` and names the remedy, where it used to exit 1 as
  `internal`. `tasqx daemon` and `tasqx mcp serve` exit 5 too when they start
  on a busy store that still needs its migration.
- **A daemon that stops answering no longer hangs the CLI** (D296). Each
  request routed through the daemon has a reply deadline: 30 s, and 10 minutes
  for `store.import`, `store.export`, `memory.import` and `memory.refresh`.
  Past it the command fails, says that a write may still land, and names
  `--no-daemon`.
- **`tasqx mcp serve` follows the MCP JSON-RPC rules** (D309). It negotiates
  protocol revision 2025-11-25, and that is now the default. A batch is
  answered with an array only under 2025-03-26 and 2024-11-05, the revisions
  that allow batching. Under later revisions, and before the handshake, a batch
  is one -32600 error and none of it runs. Each member of a batch is served on
  its own, so a panic in one does not cost the others. A line that is not
  UTF-8 gets -32700 and the session goes on. A line over 1 MiB gets -32600. An
  unknown tool, or `arguments` that are not an object (`null` included), get
  -32602. A message without `"jsonrpc": "2.0"`, with a fractional id or with
  non-object `params` gets -32600. A second `initialize` gets -32600 and the
  session keeps its first handshake.
- **`tasqx_update_memory` refuses a body that is a strict prefix of the stored
  one** (D305), as `tasqx_update_note` already did, so writing back a cut read
  cannot drop the rest of the doc.
- **The `config edit` footer and `setup` draw their key strip from key tables**
  (D302). The footer used to say up/down where `j`/`k` move, and never named
  `q`. At 60 columns pick's strip now keeps `j/k move`.
- **The README** tells a user what tasqx does for their agent, in place of
  seven screen captures, and shows the new closed-loop mark (D290). The desktop
  app's icons are drawn from the same mark, where they used to be the
  scaffold's cyan checkmark.
- **tasqx-core: `Engine::otlp_ingest`, `log::line` and `log::format_line` are
  no longer public** (D283). No code outside core could call them usefully:
  `otlp_ingest` took a type no client could import.

### Fixed

- **A migration interrupted part-way left a half-migrated store** (D308).
  Each step committed on its own and the stamp came last, so a fault late in
  the migration kept the earlier steps. Concurrent first opens also each ran
  the whole migration. Now one opener migrates, under the write lock, and the
  others wait and commit nothing.
- **Reads waited out any writer** (D269). Every open ran the migration, which
  needs the write lock, so `list`, `next`, `show` and `memory search` behind
  another process's write waited 3 s and then failed. A store that holds a doc
  with an empty frontmatter fence also took the write lock on every open.
- **A brief behind a writer waited 3 s and then lost its `briefed` record**
  (D270). It now records without waiting, and a refused record is written by
  the next write that gets the lock.
- **Sync** (#61): a corrupt or unreadable sync state or key file now fails
  `tasqx sync` and `sync --status` with the path and the error. It used to say
  sync was not set up, and `sync setup` minted a key the other machines
  refuse. Every file tasqx replaces (`export --out`, skills, `config.toml`,
  the sync state and key, the board token) is written atomically, with fsync.
- **`memory.refresh`** reads the origin files before its write transaction,
  and refuses the whole refresh if a doc it probed moved in the meantime (#56).
- **Memory search** could return a hit with no snippet when a re-import landed
  during the search, and `stale_refs` could read docs from after the search's
  snapshot (D288).
- **`@working`** read its archive and project checks outside the list's
  snapshot, so one list could mix two commits (#92).
- **`tasqx next`'s resume** showed a removed note as an empty body and hid the
  newest live note.
- **The OTLP receiver** serves each connection on its own thread, so one slow
  client no longer blocks the others (#57).
- **Token attribution**: a task waiting on its transcript retries on its own
  backoff, and an unparseable `window_end` gives up (#55).
- **The HTML report's Next 5** ranks by the exported urgency instead of its own
  weights, and its fallback reason says "ready task" (#58).
- **Tracked time and estimates are spelled by one formatter** on the card,
  `show`, the report, the markdown detail table and the HTML page (#59).
- **The dashboard's auto-refresh** never fired while keys were being pressed,
  and re-read the whole store every 5 s when nothing had changed. It now
  re-reads only when the store changed, or once a minute (D286). `p` and `N`
  no longer leave the alternate screen, so the shell's scrollback no longer
  flashes between screens (D58).
- **Below the 40x12 floor a key nobody could see still wrote to the store**
  (D285): `s` in pick started a task, `a` in notes archived a note. Under the
  "window too small" warning only `q`, Esc, ctrl-c and a resize act now, and
  the warning says `q to close`. A cut line no longer splits an emoji or a
  wide character, or overflows a window narrower than its own mark.
- **`config edit`'s live preview** missed a theme file rewritten under the same
  name (#36).
- **The daemon's log** was written under the daemon's own locks and from
  threads with no sink; codex drift lost its stderr and the configured sink
  (D281).
- **Tasqx Desktop on Windows froze on its first send** to the daemon (D293).
  A slow connect could also overwrite a later one, and a replaced
  connection's close could tear down its successor. With no daemon at its
  address, the app now names the address and the command that starts one,
  where it used to retry without saying why (D303).
- **The release checks the Homebrew and Scoop token before it publishes**
  (D295). v0.16.0 published on an expired token, so Homebrew and Scoop stayed
  two releases behind until it was rotated.
- **serde_json 1.0.157** clears RUSTSEC-2026-0649, -0650 and -0659 (#46).

### Performance

- **`task.list`** reads only the rows its filter can return, ranks candidates
  from a lean scan, and reads only the returned rows whole. A status filter
  uses an index (D268, D272, D275, D289).
- **Memory search and the meaning index** read stored vectors in plain scans
  and read each hybrid match once (D271). Every connection maps the file and
  keeps a 64 MiB page cache (D273).
- **Every command** parses `config.toml` once and builds the command tree once
  (D274). A CLI `add` checks for duplicates beside its write instead of before
  it (D277).
- **The daemon** with token attribution on no longer rescans every completion
  after each write (D276).
- **The TUI** measures a cut in cells, and pick no longer rebuilds its card and
  summary on every frame (D285).

## 0.16.0

Quick-capture notes: an idea or a URL to read later, kept apart from tasks and
memory until it is promoted into one. A new `Entity` variant makes this a minor
bump for tasqx-core.

### Added

- **Notes** (D241, #926). `note.add`, `note.list`, `note.get`, `note.update`,
  `note.remove` and `note.promote` on the JSON API, and six MCP tools
  (`tasqx_add_note`, `tasqx_list_notes`, `tasqx_get_note`, `tasqx_update_note`,
  `tasqx_remove_note`, `tasqx_promote_note`). `note.list` and `note.get` take
  `max_body_bytes`, D148's marked cut; over MCP a listed body is cut at 640
  bytes and `tasqx_get_note` reads it whole. A note scores no urgency, stays out
  of `@working`, reports and memory search, and travels in `store.export` /
  `store.import` like a memory doc. `note.promote` files it as a task or a memory
  doc in one transaction and archives it; promotion is final.
- **`tasqx note` and `tasqx notes`** (D241, #927). `tasqx note <text…>` jots one
  down, `tasqx note <id>` prints it, and `tasqx note <id>
  edit|archive|unarchive|rm|promote task|memory` changes it. `tasqx notes` lists
  them (`--links`, `--archived`, `--all`, `--search`, `--project`).
- **Prebuilt aarch64 Linux archives** (D259, #3). A tag now builds
  `aarch64-unknown-linux-gnu` on GitHub's own arm64 runner, with the suite
  running there, and `install.sh`'s `Linux/aarch64` arm serves it — so the
  one-liner works on 64-bit ARM Linux, including the M5Stack CardputerZero that
  reported the need. 32-bit ARM (`armv7l`) is still refused by name, and musl
  stays unbuilt until it is reported (D61). The release also gains no ARM test
  job on pull requests: the suite runs on that runner once per tag.

### Changed

- **rusqlite 0.41.1, libsqlite3-sys 0.39.1 and pulldown-cmark 0.13.6** (D258,
  #4). The bundled SQLite moves from 3.53.2 to 3.54.1. `tasqx-core` gains
  **`Engine::conn_mut`** (additive) because rusqlite 0.41's `busy_handler` now
  takes `&mut self`; nothing in the engine itself uses it, since every write
  keeps the `&self` shape through `Transaction::new_unchecked`. The declared Rust
  floor stays **1.95**, re-measured after the bump — and the comment under it now
  names the constraint that actually holds it there (`AtomicUsize::try_update` in
  `daemon.rs`), not libsqlite3-sys, whose build script carries its own
  `macro_rules! cfg_select` and never required 1.95.
- **Standing rulings over the session budget keep their gist where it fits**
  (D246, #4178). The first rulings keep their gist until the 3 KB budget is
  full and the rest are titles, instead of titles only for all.
  `McpServer::rulings_section` takes a task, ranks the rulings by relevance to it,
  and puts first, in full, the rulings the task pins with a `pins` link (a new
  link relation).
- **tasqx-core: `Entity` gains `Note`.** Code that matches `Entity`
  exhaustively needs the new arm.
- **Breaking: `note` is no longer an alias of `annotate`.** `tasqx note 42 "…"`,
  which annotated task 42, is refused with exit 2 and the hint
  `tasqx annotate 42 "…"`; scripts that used the alias need `annotate` (D241,
  #927).

### Fixed

- **Two RUSTSEC advisories are cleared** (D258, #4). `libsqlite3-sys 0.38.1`
  carried CVE-2026-119375 (RUSTSEC-2026-0459), in the SQLite build every user's
  binary links; `pulldown-cmark 0.13.5` carried RUSTSEC-2026-0433 (quadratic
  parsing with `ENABLE_WIKILINKS`, which tasqx does not enable). `deny.toml`
  gained no exception — the policy document names "the gate is red" as an
  unacceptable reason for one.
- **A store merge no longer folds two projects' files that share a bare legacy
  source** (D257, #5321). A pre-D203 import keyed `README.md` with no repo name,
  so `store.import` (and `tasqx sync`) folded one repo's README onto another's.
  The merge now folds only when the two docs' projects agree or one is unset;
  otherwise the whole import is refused with `conflict`, naming both docs and the
  key that settles it: the stored file's own D203 key when this machine has the
  file, otherwise `tasqx memory refresh` on the machine that does.
- **`memory.refresh` re-keys a legacy source** to the D203 key, `README.md` to
  `repo/README.md`, when the file is on this machine and the new key is free.
  The result gains `rekeyed` and `rekey_blocked`, always present;
  `tasqx memory import --refresh` prints a note for each.

## 0.15.0

A filter finds a task by its words, `tasqx sync` keeps stores in step through a
storage connector, and memory search ranks by meaning as well as words. This
release also trims tasqx-core's public API, which is why it is a minor bump.

### Changed

- **tasqx-core: the title terms are public** (D210, #815). `Pred::AnyStatus`,
  `Pred::Title`, `MatchCtx::title` and `Vocabulary::Text` (with `title:` in
  `VALUE_PREFIXES`) are now part of the filter API, and `Filter::matches` evaluates
  title terms. A bare word in a filter is a title term, and `status:any` means every
  status.
- **tasqx-core: `daemon::serve_with_notifier` and `Filter::matches_titled` are
  removed.** The first had no callers; use `serve_with_options` with
  `DaemonOptions::notifier`. For the second, set `MatchCtx::title` and call `matches`.
  Code that builds a `MatchCtx` by hand, or matches `Pred` or `Vocabulary`
  exhaustively, needs the new field and variants.
- **`tasqx setup --list` shows only the agent tools found on PATH**, Claude Code
  included, and a one-line hint says how to install one when none is (D224, #1149).
- **One TOML parser.** `config.toml` and theme files are read with `toml_edit`, the
  parser that already wrote them, so a file `config set` accepts always reads back
  (TOML 1.1). The hand-rolled flag-suggestion and settings extras are gone (D229,
  #737).
- **The docs have one page per topic.** The site's scheduling, reminders, daemon,
  data and themes pages merge into the wiki pages that cover them (old links still
  resolve), the manual's twelve topics render from the wiki, and every console
  excerpt in the wiki names the capture it comes from (D226, D231, #699, #706, #733).
- **API: the lifecycle verbs take `expected_rev`.** `task.start`, `stop`, `done`,
  `cancel` and `reopen`, and now `check.set`, `annotation.add`, `dependency.add` and
  `dependency.remove`, answer `conflict` when the task has moved on. `event.revert`
  can be made conditional on the caller's own last write, and a request envelope
  takes an optional `actor` that lands in `events.actor` (D232, #638, #639).

### Added

- **Task claims, so two agents never work the same task.** `tasqx claim` and
  `tasqx_claim_task` take a lease (30m by default, 24h at most; claiming again
  renews) that keeps another holder from starting, stopping, completing or
  cancelling the task without `--force-claim`, and out of their `tasqx next`; `tasqx release` gives it
  up and an expired lease is anyone's. A plain `list`, the board and the report
  still show claimed work, with its holder; `@claimed` lists live claims.
  Starting a task never stops another holder's running task while that holder
  claims it (D236, #2328).
- **`tasqx git event` lets a pull request move its task** (D239, #2329). A branch
  named `task/<id>-<slug>` names the task; `opened` starts it, `merged` completes it
  with `Merged <pr> (<sha>)` as the delivery note when every check passed, and
  `closed` adds a note. The branch, PR and merge commit are listed by `show`, `brief`
  and the desktop inspector, and travel with export, import and sync. tasqx never
  asks GitHub: the caller reports the event (API `git.event`).
- **A triage inbox for proposed work.** `tasqx add --triage` (MCP `status: "triage"`,
  or every MCP add once `mcp.add_status = triage`) files a task outside `@working`,
  `next` and the urgency ranking; `--discovered-from` links the task it was found on.
  `tasqx triage` lists the inbox with the tool that filed each one, and `tasqx accept`,
  `decline` and `duplicate` (`task.triage`, MCP `tasqx_triage_task`) settle it; undo
  covers accept and decline. `status:triage` filters, a new `duplicates` link, and a
  triage count on the dashboard, the HTML report and the desktop app, and a Triage
  column on the board (D238, #2330).
- **tasqx-core: `Status::Triage`** (D238). Code that matches `Status` exhaustively
  needs the new variant; `Status::ALL` has six members.
- **`tasqx sync`** pulls, merges and pushes a store's snapshot through a
  `tasqx-remote-<name>` connector (folder and Cloudflare R2 ship), sealed with
  XChaCha20-Poly1305 under a key from the store's passphrase (D198-D202).
- **`tasqx config edit` has a Sync section.** `c` connects a `tasqx-remote-*`
  connector found on PATH through a form of its own fields and the sync passphrase,
  `s` runs `tasqx sync`, and `d` disconnects, leaving the remote untouched. It saves
  through the same write as `tasqx sync setup` (D233, #1177).
- **Every release archive carries `tasqx-remote-dir` and `tasqx-remote-r2`**, and
  the Homebrew formula and Scoop manifest install both, so `tasqx sync setup` finds
  a connector without building one (#1177).
- **Syncing Between Machines and Writing a Connector.** A wiki page walks through
  a shared-folder start, Cloudflare R2 setup, what merges and wins, and headless
  use; a guide documents the connector protocol for a storage backend of your own
  (#1177).
- **Memory docs say when the code they cite is gone.** `tasqx memory verify` reports
  each doc as `ok`, `missing_path`, `missing_symbol` or `unverifiable` against the
  current git checkout; search hits, `memory show` and an agent's standing rulings
  carry `stale_refs`. Existence and text checks only, nothing indexed (D235, #2332).
- **Memory search ranks by meaning beside words**, fused by reciprocal rank, and every
  hit says why it matched (D196).
- **`add` and `memory add` warn about near-duplicates.** Up to three open tasks of
  the same project, or indexed docs, that read like the new one are named on a
  `note:` line, and as `similar` in `--json` and over MCP (always present, empty
  when none); an open task with the very same title (case and spacing aside) is
  always named first. The write happens either way (D237, #2341, #2350).
- **Memory search narrows by source.** `tasqx memory search --source-prefix
  .lessons/` (and `source_prefix` on `tasqx_search_memory`) returns only docs
  whose source starts with it, literally and case-sensitively, before the page
  and the count, so a small set of docs is found without over-fetching (D240,
  #2358).
- **`undo` reaches done, cancel, tag and modify; `tasqx unarchive`** (D215). Notes can
  be named by position or id prefix and moved to another task (D211).
- **A byte-identical `memory import` is a no-op** (the doc keeps its rev, modified and
  events, and the summary says unchanged), and **`task.brief` pages a long annotation
  history** instead of overrunning the response budget (D220).
- **`tasqx setup` covers Codex CLI and Gemini CLI** as well as Claude Code: for each one
  on PATH it registers the MCP server through its own `mcp add` and installs the skills
  (`codex:mcp`, `gemini:retro` and so on for `--only`) (D224).
- **`tasqx board` opens a live kanban in the browser.** Five state columns by
  urgency, search, lanes and a detail panel, repainted when the daemon pushes a
  change. It binds 127.0.0.1 only and hands its token over once as a cookie;
  `board.port` or `--port` fixes the port (D228, #637).
- **The board edits too.** Drag a card to start, stop, complete, reopen, cancel or
  set its priority; the card panel edits checks, notes, due, estimate, wait,
  scheduled and dependencies. Every write carries the card's rev and `actor=board`,
  a stale card gets a conflict instead of overwriting, and `--scope read` refuses
  every write (D232, #638, #639).
- **`graph.query` answers whole-store questions**: `root: null` with
  `select: blocked` or `orphans` (D225, #809).
- **`report.outcomes` gains `unbriefed`.** `task.brief` and the memory half of
  `tasqx_start_timer` record a `briefed` event, and the report counts completions
  that never read a brief (D227, #99).
- **Tasqx Desktop** edits a task from the inspector (with `expected_rev`, the draft
  kept through conflicts and reconnects), starts, stops, completes and reopens,
  ticks checks, adds notes, checks, blockers and tasks, and offers an opt-in notice
  when a newer release exists. It never downloads or installs anything (D10, D230,
  #694, #695).

### Fixed

- **`next`'s summary is the opening note's first paragraph as written**: it ends
  at a blank or whitespace-only line, with `\r\n` line ends too, and a removed
  note is no longer shown (#2341).
- **Windows: a dropped client frees the daemon's admission slot** at once instead
  of lingering in the pipe pool (#1168).
- **Desktop: a row with no dependencies shows a dash in Blockers, not 0**, and an
  event for the open task re-reads the inspector without losing an open draft
  (#694, #1142).
- **Test-suite flakes**: daemon and watch tests wait for an answered request, and
  the setup tests run on every OS (#1149-#1153).

## 0.14.0

Token spend is now measured, not guessed. A task done in Claude Code gets its
token counts from the transcript that did the work, and `tasqx tokens recompute`
backfills that measurement for tasks completed before this release (D188).

### Changed

- **Token spend comes from the Claude Code transcript.** tasqx finds the session
  that did a task by the task's own start or completion call in the transcript
  (the `tasqx_start_timer` / `tasqx_complete_task` MCP call, or a Bash
  `tasqx start` / `tasqx done`, within ten minutes of the task's window), counts
  that session's subagent logs once, and records the result at confidence `high`.
  It supersedes a self-reported count for the same task; self-report remains the
  fallback when no transcript is found. Tasks running in parallel in one session
  contest the samples their windows share, and a contested sample is counted for
  neither (D50, D188).
- **The HTML report names its windows.** The token section reads "Token spend ·
  all time", and throughput bars are labelled by their Monday–Sunday span
  ("21–27 Sep", "28 Sep – 4 Oct"), with the current week's tooltip marked
  partial (#818).
- **`tasqx_complete_task` says the transcript wins.** Its description now tells
  agents that a transcript measurement takes precedence and self-report is the
  fallback.

### Added

- **`tasqx tokens recompute` backfills measurements.** For every done Claude Code
  task with no measured (log-parse or OTLP) row, recompute locates its transcript
  and appends a `high` measurement beside any self-report (`locate`); a task it
  cannot measure — no transcript found, or every sample contested — is reported
  as `skipped`. Dry-run by default, `--apply` writes, and a second run changes
  nothing (#817, #819).
- **tasqx-core: `compute_attribution_located`, `pending_attributions_located` and
  `LocatedNeighbour`** carry the tasks located to the same session file, so their
  overlapping windows contest each other (#816).

### Fixed

- **A replayed transcript message counts once.** Samples dedupe on message id
  plus request id, with a timestamp fallback for subagent replays (#816).
- **Recompute keeps a located measurement.** `tokens recompute --apply` no longer
  downgrades a transcript-located `high` row, or deletes it beside a self-report
  (#817).
- **`tasqx tokens --help` describes recompute's real scope** (#820).

### Deprecated

- **tasqx-core: `attribution::compute_attribution` and `pending_attributions`**
  are thin wrappers over the `_located` variants and will be removed in the next
  minor release.

## 0.13.0

This release is about moving a store between machines and keeping memory
honest about what it read. `store.import` can now merge two live stores
instead of only restoring one, and preview that merge first. An imported doc
remembers the file it came from, so a search or brief says when that file has
moved on. The MCP server hands an agent the rulings that apply without an extra
call, and the desktop preview gains a Memory Explorer and a knowledge graph.
No existing answer changes, except that four unused public items leave
`tasqx-core` (see Changed).

### Added

- **`store.import` merges.** `merge: true` unions a task the store already
  holds instead of replacing it: notes, checks, tags and edges are combined,
  and scalar fields take the newer `modified` (D185). `dry_run: true` previews
  an import without keeping it (D184).
- **Memory knows where a doc came from.** An imported doc records its origin
  file. `tasqx memory import --refresh` re-reads every doc whose file changed
  and reports the ones that vanished, a search or brief hit says `stale` when
  its file moved on since the import, and MCP `initialize` refreshes imported
  docs from disk so a session opens on the working tree (D180, D182).
- **`tasqx_start_timer` answers the task's memory.** Starting a task over MCP
  returns the memory hits `tasqx_brief_task` would (three by default;
  `include_memory: false` skips them), and `tasqx_list_tasks` with `@working`
  and `tasqx_add_task` carry up to three ruling titles for the project (D186).
- **Links travel in the archive.** `store.export` and `store.import` carry the
  links table, and an import resolves link ends (D180, D181).
- **ripwire hint.** `tasqx setup`, MCP `initialize` and both installers say
  whether ripwire is on PATH and name its repository; tasqx never fetches it
  (D178).
- **Desktop preview.** A dashboard, task table and inspector, and projects
  screen (#691); a Memory Explorer to search, browse, open, add and remove
  memory docs and task notes (#692); and a knowledge graph of a task and
  memory neighbourhood with filters, pins, saved views and inferred-edge
  promotion (#693).

### Changed

- **`memory import`'s `source` is relative to the git top level**, so `docs/`,
  `./docs/` and an absolute path name one doc (D178, D179).
- **`tasqx-core` public API:** `attribution::totals_in_window`,
  `attribution::totals_in_window_excluding`, `types::Project` and `types::Tag`
  are removed; nothing used them. Nothing else in the API changed.
- **Internal only:** the CLI renderer is split into modules and duplicated core
  helpers are collapsed, checked against a 122-screen behaviour baseline CI now
  compares on every PR (D187). CI also fails a PR on an unused dependency or a
  semver break in `tasqx-core`.

### Fixed

- **Import:** the duplicate-source scan was quadratic and a dry run minted a
  different `dropped_id` than the real run (D183); a doc two machines minted was
  refused as a conflict nobody could resolve (D182); a short_id another task
  holds, a payload id reaching another row, an unvalidated stamp, an annotation
  after its tombstone and a self-link all slipped through (D177, D181, D185).
- **Memory:** a literal backslash and a symlink alias collapsed onto the wrong
  `source`, a symlink alias refused the whole batch, and a dead superseded scan
  failed a committed import (D179).

## 0.12.0

This release is mostly about what tasqx reports back, and about being able to
correct it. A running clock now counts toward tracked time, a total that went
wrong can be adjusted with the reason on the record, a note can be edited in
place instead of deleted and retyped, and a harness that reports a single
token number finally has somewhere to put it. Exports stop over-sharing: a
filtered one carries only what its tasks need. Tags become lowercase
everywhere, which merges duplicates in an existing store the first time 0.12.0
opens it, so read the first Changed entry before upgrading.

### Added

- **A token count that isn't split into input and output.** Many agent
  harnesses report one number, and there was nowhere to put it: the whole
  count had to go in `input_tokens` or be dropped. `total_tokens` is now its
  own kind of measurement, taken by `tasqx done` and `tasqx_complete_task`
  and refused beside a split count. It is never folded into the four buckets,
  shows as "total (unsplit)" wherever a task's tokens are shown, and counts in
  full toward the budget gauge.
- **Recording a token count after the fact.** `tasqx tokens add 602 --total
  37898` and the new MCP tool `tasqx_add_tokens` attach a count to a task that
  is already done, without hand-building an API envelope. Over MCP the
  measurement is always recorded as a self-report at medium confidence — an
  agent cannot certify its own count as telemetry-grade — and what each
  confidence grade means is now written down in the tool descriptions and the
  token-accounting guide.
- **Correcting tracked time, with a reason.** `tasqx adjust <ref> <delta>
  --reason <text>` (MCP `tasqx_adjust_tracked`) folds a signed amount into a
  task's tracked total instead of overwriting it, records the delta and the
  reason on an event, and can be taken back with `tasqx undo`. The task shows
  the running correction beside its tracked time, so hours banked by a stalled
  harness no longer quietly skew what a task cost. An adjustment that would
  take the total below zero, or that carries no reason, is refused.
- **Editing an annotation in place.** `tasqx annotate <ref> --edit <id>
  <text>` (MCP `tasqx_update_annotation`) replaces a note's body and keeps its
  id, its position and when it was written, so correcting a wrong description
  no longer means deleting the note and promoting the next one into its place.
  Search re-indexes the new text, `--expected-rev` guards against a concurrent
  edit, and the change is undoable.
- **Sorting by estimate or tracked time.** `tasqx list --sort estimate` and
  `--sort tracked` (also `sort` over the API and MCP) rank the biggest items
  first, which is what grooming a backlog actually needs and what urgency
  cannot answer. Both compare real durations rather than the stored text, so
  four hours outranks ninety minutes, and a task with no estimate — or one
  never started — sorts last whichever direction you ask for.
- **Charts take the same filter as everything else.** `tasqx chart
  throughput`, `heatmap` and `burndown` now accept the filter language
  `list`, `report` and `agenda` already take, so `tasqx chart burndown
  project:work +urgent` draws the chart for one project's urgent work instead
  of the whole store. `chart burndown --project <name>` still works and means
  the same thing.
- **Scoping a whole imported folder.** `tasqx memory import <dir> --project
  <name>` files every document in that folder under one project in a single
  call, which is what an agent reaching tasqx through the CLI alone needed to
  land its imports scoped. Re-importing without the flag leaves a document's
  project alone; naming one moves it. Every memory hit now also says which
  project it came from, so a cross-project result is recognisable.

### Changed

- **Tags are lowercase and cannot contain whitespace.** `+Perf` and `+perf`
  used to be two different tags, and `+has space` needed quoting everywhere it
  was named. A tag is now stored in one spelling — lowercased — by every door
  that writes one, filters lowercase what they match against, and whitespace
  is refused with the hyphenated form suggested. An existing store is migrated
  the first time 0.12.0 opens it: names are lowercased, runs of whitespace
  become a hyphen, and duplicates are merged with no task losing a tag. Each
  task touched records an event listing what changed, which `tasqx undo`
  deliberately refuses to reverse.
- **A filtered export carries only what its tasks need.** `tasqx export
  project:ledger` used to filter the tasks and then ship every memory
  document from every project, every project row and the entire event log —
  a leak the moment the file is shared. It now carries only the projects the
  filter names or its tasks reference, only the documents scoped to those
  projects, and only the events of what it exports; the header reports what
  was dropped. `--include-unscoped` widens it to documents that belong to no
  project, and is refused when there is no filter to widen. An unfiltered
  export is byte-for-byte what it always was.
- **A recurring task's next occurrence keeps its description and its checks.**
  A spawn used to come back with its fields only: no description note, no
  acceptance checks, and nothing saying which task it followed. It now copies
  the description verbatim and every check, reset to open, and records the
  task it came from — shown as "every week from #604" on the card. A brief on
  a spawn also opens with a "Last time" section quoting the previous
  occurrence's delivery note.
- **Errors over MCP name MCP remedies.** A stale-revision conflict used to
  tell an agent to run `tasqx show 1 --json` and retry with `--expected-rev`,
  a shell command and a flag over a transport that has neither. It now names
  `tasqx_get_task` or `tasqx_get_memory` and `expected_rev`, and the CLI keeps
  its own wording — including for `memory update`, which had the fault the
  other way round and printed an MCP tool name at a shell.
- **A check can be named by its position.** `check.set` and `check.remove`
  take either a check id or a 1-based position in the order the task lists
  them, and on the CLI an all-digit word is read as a position. A miss no
  longer answers with the id you mistyped and nothing else: it lists every
  check by position, id and first words, as does removing an annotation that
  is not there, and completing a task with a check name that matches none.
- **A title with CLI shorthand in it comes back with a warning.** Adding a
  task titled `fix crash +bug due:friday` over the API or MCP stored the whole
  line as the title, with no tag, no due date and nothing said. The title is
  still stored as written — only the CLI expands shorthand — but the response
  now names the words that looked like shorthand.

### Fixed

- **A task card could lose its Description and Delivered rows,** because both
  were read from whichever page of annotations the call happened to ask for:
  asking for no annotations dropped both. They are now read independently of
  the page. Completion also pins the delivery note, so a remark written
  afterwards no longer replaces it in the Delivered row; reopening a task
  clears the pin.
- **`tasqx brief` handed the task's own notes back as memory hits,** verbatim,
  below the card that had already printed them in full. They are now excluded
  from the search itself rather than after the fact, so the hits a brief shows
  are all from elsewhere and a sibling task's ruling can no longer be crowded
  off the page by notes that were never going to be shown.
- **Tracked time read as zero while a clock was running.** Starting a task and
  working for two hours left `list`, `show`, `brief`, the card and the report
  summary all reporting no tracked time at all, because only closed intervals
  counted. Every one of them now includes the interval still open, and the
  card's status row says so: `tracked 4m (running)`. The dashboard, which was
  adding the elapsed time itself, no longer counts it twice.
- **Importing a store could roll a memory document back to an older
  revision.** Restoring an export taken before a document was edited replaced
  its title and body with the stale snapshot, silently, and reopened the
  overwrite that the revision guard exists to prevent. The import now refuses
  with a conflict, the same way it already did for a task.
- **An imported document's timestamps were stored exactly as written,** so a
  hand-written import with a lowercase `z` or a UTC offset sorted by its own
  characters and `memory list` could show an older document above a newer one.
  Document timestamps now pass the same date check a task's do, and an
  unreadable one is refused by name.
- **Two memory documents could claim the same source.** Re-importing a folder
  then replaced whichever one the database happened to find first, leaving the
  other stale, and a single import naming one source twice reported two
  documents where it had written one. A source now names exactly one document:
  adding, updating or importing onto a source another document holds is a
  conflict that names it, and an import naming a source twice is refused
  before anything is written. An existing store keeps the source on the most
  recently modified of a set of duplicates and clears it on the others,
  deleting nothing.
- **Two gaps in the telemetry tests,** neither of which changed how tasqx
  behaves: a test could fail on Windows CI because it raced the daemon's idle
  shutdown rather than anything it was meant to check, and the warning that
  fires when OpenTelemetry is enabled with no daemon reachable was only ever
  tested for the case where nothing answers.

## 0.11.0

This release is mostly about getting tasqx set up and understood. `tasqx setup`
installs the Claude Code integration in one screen, the API and MCP reference
pages are generated from the engine itself instead of hand-typed prose, and the
README is now a short pitch that links out to the wiki for everything else.
Four bugs are fixed, from a sort order that could favour an older task to a
memory snippet that read as two paragraphs.

### Added

- **`tasqx setup` installs the Claude Code integration in one screen.** It
  registers the MCP server (`claude mcp add --scope user`) and writes the
  bundled `tasqx-workflow` and `retro` skills to `~/.claude/skills`, shown as
  an interactive checklist on a terminal or a flat list with `--list`. A skill
  file that differs from the bundled one is kept unless you tick it or pass
  `--force`, and setup never touches `~/.claude.json` itself — it drives
  `claude mcp add`, because Claude Code owns that file.
- **A generated API and MCP reference.** The reference pages `tasqx docs` and
  the documentation site render now come from the engine's own parameter
  table, the MCP tool schemas and the documented response shapes, instead of
  prose that could drift from what the server actually does. Objects also
  gained their own pages — Task, Project, Annotation, Check, Dependency,
  Memory document, Event and Token measurement — each listing the fields that
  belong to it, exactly once, alongside the methods that read or write it.
- **The README is the pitch; the wiki is the manual.** It opens on why you'd
  want tasqx and links out to `docs/wiki` for install fine print, the MCP tool
  roster and everything else you only need once you're using it. It now opens
  on a VHS-recorded hero GIF showing the loop a user repeats — add a task with
  its project, due date, priority, tag and estimate, make a second task wait
  on it, then find the first again by fuzzy search down to its card — and
  several feature rows carry their own short GIFs.

### Changed

- **Agent guidance now recommends the task card only when a person is
  deciding on a task** — one being proposed, or one asked about by name.
  Starting or completing a task is one line instead
  (`▶ #<id> <title> · <priority> · <estimate> · <passed>/<total> checks` /
  `✔ #<id> done · <passed>/<total> checks · unblocked #<n>`), built from
  information the agent already holds. The card itself renders the same as
  before.

### Fixed

- **`task.list`/`tasqx list` sorted by created or modified time could put an
  older task above a newer one** when one timestamp landed on a whole second
  and the other didn't — the comparison ran on the timestamp text, where a
  trailing `Z` outranks a digit. Both sort orders now compare true time.
- **The dashboard's detail overlay showed "blocked by #N" in red for every
  dependency,** even when the task itself was done or its blocker was done or
  cancelled. It now shows only the blockers that are actually still open.
- **`tasqx brief` and `tasqx show` on a terminal packed acceptance checks into
  the two-column field grid**, crowding a short check beside a field like
  `rev`. Checks now print in their own block below the fields, one per line.
- **A memory hit's snippet in a task brief could split across a blank line
  and read as two paragraphs,** in the MCP/markdown and card views alike. It
  now prints on one line.
- **Every API method's guard against an unknown parameter key and a missing
  required one now has test coverage across the board,** closing gaps where
  25 of 42 methods went unchecked for an unknown key and only the first of
  several missing required keys was ever probed. The guards themselves were
  already correct; no method's accepted input changed.
- **The documentation site's tables no longer run off a phone screen,** and
  the install section on GitHub Pages offers the right installer for each OS
  and architecture instead of only Homebrew or a `cargo build` line.

## 0.10.0

This release is mostly about AI agents. A correction you give once is now
remembered: a memory doc can be marked standing, and every new MCP session
starts with that project's standing rulings. The tool list an agent pays for
on every prompt is about a quarter smaller, and a task can be shown as a card.
Two defaults changed in ways a script or an agent setup can notice, so read
the first section before upgrading.

### Changed: check these before upgrading

- **`tasqx done` refuses a task that still has open blockers.** It used to
  complete it silently, which left a dependent done ahead of the work it
  depended on. It now exits with `conflict` (exit 5) and names each open
  blocker. `--force` (MCP `force: true`) completes it anyway, the override is
  recorded on the event, and `tasqx report --outcomes` counts it under a new
  `forced` metric. A script that completes tasks out of dependency order needs
  `--force` or a reorder.
- **MCP reads answer less by default.** `tasqx_get_task` and `tasqx_brief_task`
  send the rendered view only, and `include_json: true` brings back the JSON
  block. `tasqx_list_tasks` sends nine fields per row with null keys left out,
  and `fields: []` returns the whole row. `tasqx_search_memory` and the brief
  leave out each hit's bm25 `rank`, and `include_rank: true` restores it.
  `tasqx_list_memory` pages twenty rows of `id`, `title`, `source` and
  `modified`, and `include_preview: true` restores the rest. The JSON API and
  the CLI still return every field, so this affects only agents that parsed
  the dropped ones.
- **The brief shows five memory hits instead of ten,** in the CLI, the JSON
  API and MCP alike. `--memory-limit` (`memory_limit`) still asks for more.

### Added

- **Standing memory.** `tasqx memory add --standing` marks a doc as a ruling
  for every session of its project, or of every project when it has none.
  `memory update --standing true|false` sets or clears the mark, and
  `memory list --standing` shows the marked docs. Over MCP, `tasqx_add_memory`,
  `tasqx_update_memory` and `tasqx_list_memory` take `standing`. An existing
  store gains the flag when it is opened, and exports carry it. Past fifteen
  standing docs in one project, `add` answers with a hint to merge or clear
  some.
- **New MCP sessions start with the project's standing rulings.** The
  `initialize` instructions now end with them. The project is taken from the
  folder `tasqx mcp serve` runs in, or the nearest parent folder named after a
  project, so a git worktree finds its repo. Failing that, the default project
  is used. Standing rulings come first and are never dropped. The project's
  newest other docs fill the rest of a 3 KB budget, under a separate heading
  that marks them as context rather than rules. With nothing to show, the
  instructions are exactly what 0.9.0 sent.
- **Task cards.** `tasqx show`, `brief`, `next` and `why` take `--card` and
  print a task as a fixed 72-column box, with `--ascii` for plain borders.
  `tasqx_get_task`, `tasqx_brief_task` and `tasqx_complete_task` take
  `view: "card"`, so an agent can hand a person the same box. A completion
  asked for the card answers with the closing card, which saves a second read.
- **Shorter tool descriptions.** Every MCP tool description now states only
  its contract. The whole tool list shrank from 42.7 KB to about 31 KB, which
  is roughly 3,000 fewer tokens on every prompt for clients that load all
  tools up front. The reasoning moved to DESIGN.md, where
  `tasqx_search_memory` finds it once the docs are imported.
- **The brief keeps room for rulings.** Half of the brief's memory hits are
  reserved for knowledge docs, so a project's many task notes can no longer
  bury the decisions that govern it.
- **A documentation site.** The guide `tasqx docs` opens offline is also
  published at https://dimitritholen.github.io/tasqx/ on every push to `main`.
  Its screens are real captured terminal output shown as text, and CI fails
  when a screen no longer matches what the binary prints.
- **`TASQX_NOW` pins the clock.** Set it to an RFC 3339 instant and every date
  tasqx prints or stores uses that instant. It exists for reproducible
  screenshots and tests, and `tasqx about` says when a pin is active. An
  invalid value exits 2 before anything is written.

### Fixed

- **A done task could still report unmet blockers,** so `task.get` answered
  `blocked: false` next to a non-empty blocker list. A closed task now has
  none, and every reader uses the same rule.
- **`tasqx_get_task` could exceed the MCP response budget** when the caller
  named its own page size. The budget now always holds. An oversized note is
  cut in the response with a marker, the store keeps it whole, and
  `max_body_bytes` raises the cap.
- **`memory list` could show an older doc above a newer one** when their
  timestamps had different lengths. It now orders by the actual instant.
- **Re-importing a markdown folder did not bump a doc's revision,** so an
  update holding the old revision could overwrite the import. The import now
  bumps it, and that update gets a conflict instead.
- **An MCP call with `arguments: null` skipped `tasqx_list_tasks`' defaults.**
- **`tasqx docs` could exit outside its JSON envelope** when the page could
  not be written.

## 0.9.0

One addition aimed at the first minute after `claude mcp add tasqx` — the
server now tells an agent *when* to use it, not only what it can call — and one
ordering defect that could hand any reader the wrong annotation.

### Added

- **`initialize` carries `instructions`.** Every MCP host that surfaces server
  instructions (Claude Code and Cursor put them in the agent's system prompt)
  now receives a condensed workflow with no setup: search memory before
  deciding, track multi-step work as tasks, brief, start, annotate and
  complete each one, store decisions with their reasons, import your markdown
  on day one, and always spell the verb. The text is built from the server's
  scope: under the default read-only scope it names no write tool, says once
  that the server is read-only, and tells the agent to put what it could not
  store into its reply instead of dropping it. A test binds every tool name in
  the text to the live roster, so a renamed tool cannot ship inside a system
  prompt that calls the old name. The paste-anywhere block in
  [Giving an agent memory in any client](docs/guides/agent-starter-prompt.md)
  remains the fuller version, for hosts that ignore or truncate the field.

### Fixed

- **Annotations could come back out of order, with a newer note paged out and
  an older one in its place.** The sort key was the stored timestamp text,
  whose fractional second is variable-length — trailing zeros trimmed, the
  fraction gone at a whole second — and compared as text an older stamp can
  sort above a newer one. Two notes written inside the same millisecond, which
  is what an agent annotating in a burst produces, were enough to trigger it.
  Ordering now follows the time-ordered id, so `show`, `brief`'s "what the
  prerequisite concluded", `task.get` paging and `store.export` all agree on
  which note is the newest. Token measurements, ordered the same way, got the
  same fix.

## 0.8.0

Five things an AI agent does with tasqx got cheaper, provable, or both — and
one of them was a bug. Nothing here changes how tasqx behaves for a person at a
terminal, apart from two new verbs and two new rows on `tasqx show`.

### Added

- **`tasqx report --outcomes`** answers the question `tasqx report` never did:
  not what the work cost, but whether it worked. Rework (completions that came
  back), estimate calibration, token cost, completions with no annotation,
  abandoned work, budget overruns and unproven completions. It reads history
  the store already holds, so it has something to say the first time you run
  it. Every rate prints as `count/n` rather than a percentage, deliberately:
  3/12 and 3/3 are the same percentage and very different news.
- **`tasqx brief <ref>`** is everything needed before starting a task, in one
  read: the task, each prerequisite with **what it concluded** (its newest
  annotation), what this task blocks, and relevant memory — under a query tasqx
  derives from the task's own title, tags and project. You do not supply search
  terms, which matters because a guessed term that finds nothing looks exactly
  like a store with nothing in it.
- **`tasqx check add|set|rm`** puts acceptance criteria somewhere a completion
  can be held to them. tasqx never RUNS a check: the criterion is a claim and
  the evidence is a citation, both stored verbatim. Completing with one still
  open is not refused — it is counted by `report --outcomes`.
- **`--budget-tokens`** on `add` and `modify`: a size gauge over *fresh* tokens
  (input, output and cache creation; cache reads are not counted). It stops
  nothing. An overrun is a signal that the task was probably too big to hand
  over whole.
- **Five MCP tools**: `tasqx_brief_task` and `tasqx_outcomes` on the read
  scope, `tasqx_add_check` / `tasqx_set_check` / `tasqx_remove_check` on write.
  `tasqx_complete_task` takes `checks_passed` and `evidence`.
- **`memory.search` gains `include_unscoped`**, which widens a project scope to
  documents belonging to no project — what `tasqx memory import` produces, so a
  strict scope used to hide every imported ADR.

### Fixed

- **A timer another session was holding is no longer stopped silently.** Two
  agents on one store, neither passing `--keep`: the second `start` stopped
  every active task, so the first agent's task left `active` while it was still
  working, its remaining time went untracked, and only the second agent was
  told. Starting against a clock a different session holds is now refused;
  `--keep` still runs both deliberately. A person at a shell sees no change.
- A dashboard test asserted a panel equalled itself and had stopped guarding
  what its name claimed.

## 0.7.0

The terminal was rebuilt around a single house style: every table, card and
chart now follows the same rules. This release also adds a task browser, a
memory browser and a much more useful HTML report.

### Changed

- **Every screen reads the same way.** `list` and `agenda`:
  - carry a state rail on the left and an urgency gauge beside each figure
  - spell dates as calendar days (`today 23:59`, `tomorrow`, `Sun`)
  - draw no table rules

  `projects`, `report`, `memory search`, `config list` and the theme screens now
  follow the same layout. Every table fits the terminal it is printed on, and no
  number is ever cut to make a row fit.
- **Write commands answer with a card.** `add` and the eighteen verbs that change
  a task print the task they touched, with what changed in bold. Output piped
  from a write verb is different from 0.6.
- **`show`, `next` and `why`** spell dates as calendar days, say each fact once,
  and explain themselves.
- **`pick` is a task browser.** It shows `list`'s rows, searches with `/`, opens a
  task's card on Enter and starts it with `s`. Closing it without starting
  anything exits 0.
- **The dashboard** is one scoped task list with PROJECTS, BURNDOWN, PULSE and
  EFFORT beside it. The burndown now draws a real shape.
- **`tasqx manual`** fits the terminal it is read on and opens every page its
  contents list.
- **Charts:** the heatmap no longer paints a good day in the danger colour, and
  the throughput chart labels its series properly.

### Added

- **`tasqx memory list`** on a terminal is a browser with a live preview and a
  search.
- **Memory search:**
  - words are stemmed, so `test` also finds `tests`
  - results report `total` and `has_more`
  - search can be scoped to a project
  - a stored document can be updated in place
- **HTML report (`tasqx report --html`):**
  - opens with what needs attention
  - header tiles jump to their sections
  - search, cross-filtering, a sortable table and per-task panels, all offline
  - light by default, with a dark switch
  - a totals row and human-readable durations
- **`tasqx about`**: who made tasqx, which build you are running, and where its
  store lives.
- **`list` flags:** `--sort`, `--limit`, `--offset` and `--fields`.
- **Filtering on `priority:H|M|L`.**
- **Correcting tracked time** with `modify`: set it or clear it, and the change is
  logged.
- **Dependencies:** a blocking task can now say which tasks it blocks.
- **`tasqx config describe`**, for settings whose unit a bare number does not
  show.
- **Escaping in titles:** `\!` and `\+` put a literal `!` or `+` in a title.
- **Tokens:**
  - `task.list` has a `tokens` field and a `-tokens` sort
  - a self-reported token count can be removed
  - `otlp.status` answers whether telemetry is reaching tasqx
  - the daemon announces a first-run attribution backlog instead of working
    through it silently
- **MCP and the JSON API:**
  - `tasqx_cancel_task`
  - `tasqx_remove_annotation`, which scrubs the annotation's body from storage
  - `task.modify` echoes the resolved value of every field it set
  - `task.add` echoes the title, due date, tags and scheduled date it stored
  - the annotation body echo can be switched off with `include_body: false`

### Fixed

More than a hundred fixes across the CLI, memory, reports, the dashboard, `pick`,
filters, themes, the daemon, MCP and token attribution. The most visible:

- `undo` could reverse the wrong event after an import.
- Several write commands reported values other than the ones they stored.
- Some screens drew clipped or blank rows at narrow widths.

The full list is in the commits on the release page.
