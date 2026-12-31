# Work on tasks

Start a task, stop it, finish it. This page also covers what goes around that: what to
read before you start, tasks that wait for each other, claims, and taking something
back.

## tasqx brief

Shows what you need to know before you start a task.

```console
tasqx brief 42
```

You get the task itself, and then:

- **Depends on**: the tasks this one waited for, each with its last note. That note
  usually says how it ended.
- **Blocks**: the tasks that wait for this one.
- **From memory**: documents and earlier notes that fit this task. tasqx searches with
  the title, the tags and the project of the task. You do not have to think of search
  words.

The memory part looks only at the project of the task, and at documents without a
project. To search everything, use
[`tasqx memory search`](Memory.md#tasqx-memory-search).

`--memory-limit 3` shows at most three results. `--card` draws the task in a box, as
[`tasqx show`](Finding-Tasks.md#tasqx-show) does.

## tasqx start

Short name: `s`.

Marks a task as active and starts its clock.

```console
tasqx start 42
```

Starting a task stops the one you were working on. Add `--keep` to let both run:

```console
tasqx start 42 --keep
```

If an agent is working on a task, you cannot stop its clock this way. `start` then
exits with 5 and tells you. Use `--keep`.

`--client`, `--session-id` and `--transcript-path` are for agents. See
[Token accounting](../guides/token-accounting.md).

## tasqx stop

Short name: `st`.

Stops the clock. The time so far is kept.

```console
tasqx stop 42
```

You do not have to stop a task to see its time. `tasqx show` and `tasqx report` count a
running clock up to now.

## tasqx adjust

Corrects the time on a task, for example when the clock ran during lunch.

```console
tasqx adjust 42 -2h25m --reason "idle gap"
tasqx adjust 42 +30m --reason "forgot to start"
```

You must give a reason. It stays in the history of the task. You can also correct a
finished task. The total cannot go below zero.

`tasqx show` prints the total and the correction. `tasqx undo` takes the correction
back.

## tasqx done

Short names: `d`, `x`, `complete`.

Finishes a task and stops its clock.

```console
tasqx done 42
```

- If other tasks waited for this one, the command names them. You can start them now.
- If the task repeats, the command makes the next one and shows it.
- If the task still waits for another task, `done` refuses and names that task. Add
  `--force` to finish it anyway. `tasqx report --outcomes` counts how often that
  happens.

You can finish several tasks with one command. All of them are finished, or none is, and
one `tasqx undo` takes it back:

```console
tasqx done 42 43
```

You can also give a range, or a [filter](Finding-Tasks.md):

```console
tasqx done 42-47
tasqx done project:web +ready
```

Only open tasks are taken, unless the filter names a status. The command shows the tasks and
asks. Only `y` or `yes` changes them; Enter means no. When a task changes while the question
is open, nothing is changed and the command names that task. In a script, or with `--json`,
add `--yes`: there is nobody to ask. A filter and numbers do not go together in one command.

`tasqx cancel` takes several numbers, a range or a filter too. The answer shows the first 20 tasks and how many
more there are. The flags for tokens and for a session, below, are for one task at a time.

An agent can say how many tokens the work took:

```console
tasqx done 42 --tool claude-code --model claude-opus-5 --input-tokens 4200 --output-tokens 900
```

There is also `--cache-read-tokens` and `--cache-creation-tokens`, or `--total-tokens`
when only one number is known. Without a number, `done` prints a note that says so.
You can ignore it when you did the work yourself.

## tasqx cancel

Short names: `delete`, `del`, `rm`.

Stops a task that you will not do. The task and its history stay in your task file.
`tasqx reopen` brings it back.

```console
tasqx cancel 42
```

Tasks that waited for this one no longer wait.

## tasqx reopen

Makes a finished or cancelled task pending again.

```console
tasqx reopen 42
```

Open tasks that depend on it wait again. The command names them.

## tasqx undo

Short name: `u`.

Takes back your last step: everything that one command changed. Run it again to take back
the step before it.

```console
tasqx undo
```

It prints what it took back, and the number of the step. Read that. A command that changed
nothing is not recorded, so `undo` can reach further back than you think.

A step goes back as a whole or not at all. `undo` skips the steps of an agent and does not
mention them. It also looks past changes that came from a sync, an import or an older
tasqx. Those have no number, and a plain `undo` says when it passed over some.

You can undo these fifteen: `add`, `start`, `done`, `cancel`, `modify`, `tag`, `untag`,
`stop`, `undep`, `annotate`, `annotate --edit`, `annotate --move`, `adjust`, `accept` and
`tokens add --correct`.

If your last step holds another change, `undo` refuses and names the command to use
instead. For example, `tasqx release` takes back a `claim`. `undo` does not skip it by itself. If the step before it can go back, the message
gives its number. If not, look in `tasqx undo --list` for one that can.

```console
tasqx undo 41
```

This also takes back a step of an agent. A step does not go back when a later one changed
the same thing, such as the same field, tag or note. The dates `due`, `scheduled`,
`wait` and `remind` count as one, so a later `wait` stops an earlier `due`. An import can
stop any step on a task that it changed. The message names what is in the way.

- **After an `add`**, the task is cancelled. It is not deleted, because a computer you
  sync with would send it back. Its notes, checks, tags and dependencies stay on it, and so
  does its number. `tasqx list status:cancelled` finds it, and `tasqx reopen 42` brings
  it back. `undo` refuses when somebody else runs a timer on the task or claims it, when
  you accepted it from an agent, or when another task depends on it.
- **After a `start`**, the timer is off and no time is counted. If the `start` had stopped
  another timer of yours, that one runs again. `undo` refuses when you run a third one by
  now. It also refuses when the `start` changed a claim: use `tasqx stop`, and
  then `tasqx release`. If `--force-claim` ended the claim of somebody else, `tasqx claim`
  gives it back to them.
- **After a `done`**, the task gets its old status back. If it was running, the clock
  runs again. If the task repeats, the new task is removed too. When you already
  changed that new task, started it, linked something to it, or put a note on it, `undo`
  refuses. It also refuses when the `done` recorded tokens.
- **After a `modify`**, every field gets its old value back.
- **After an `annotate`**, the note is removed, and `undo` prints its text one last
  time. The text goes from the history and from exports, and other computers lose it at
  the next sync. This store keeps a copy for `tasqx redo`. Was it a password? Run
  `tasqx unannotate 42 <id>` too, with the `annotation_id` from `tasqx undo --json`, or
  remove such a note [with `unannotate`](Adding-and-Editing-Tasks.md#tasqx-unannotate)
  instead of `undo`.
- The history keeps both the change and the undo.

To look first, without undoing anything:

```console
tasqx undo --list
```

It shows the last 20 steps, the newest first. `--limit 50` shows more. Each has a
number, who made it (`you`, or the name of an agent), and whether it can go back now
(`yes`, `no` or `undone`). It is empty for an undo, which does not go back, and `redo` for
the one that `tasqx redo` takes now. The line under the list says which step `tasqx undo` takes, and why when it cannot. If that step is not
among those shown, a higher `--limit` shows the reason. An agent that runs the `tasqx` command itself
also shows as `you`. Changes that a sync or an import brought in, and those from
before you updated tasqx, are not in the list.

## tasqx redo

Does again what your last `undo` took back.

```console
tasqx redo
```

Run it again for the undo before that one. So after three times `undo`, three times `redo`
brings everything back. When you change something new, that ends: there is nothing to redo
any more.

- The command runs again **now**, with the values it had. A task is done at this moment, and
  a `start` starts the clock at this moment.
- An agent that changes something else is not in the way. If it changed the same field, tag
  or note after your `undo`, `redo` refuses and names that change.
- It repeats the step exactly, or it changes nothing and says why. Then type the command
  again yourself. It never repeats:
  - a `done` that passed checks, because the history does not keep the evidence;
  - a corrected token count;
  - a change to several tasks that did not change each of them in the same way, such as a
    tag that one of them had already. Due dates that `--move-due` gave them do come back,
    each on its own task.
- It also refuses when something is in the way now: it would end a claim, stop another
  timer, or make a different next task because you changed how often the task repeats.
- A note comes back with its text, but as a new note with a new id.
- Changed your mind again? `tasqx undo` takes the redo back.

## tasqx history

Shows what happened to one task, the newest first.

```console
tasqx history 42
```

Each line has the time, what was done, what changed, and who did it if that is
known. You see the last 50 changes. `--limit 200` shows more.

## Dependencies

Say that one task has to wait for another. The task that waits is **blocked**: it is
not in `tasqx list` or `tasqx next` until the other task is finished.

### tasqx dep

Makes one task wait for another. The task that waits comes first. Here task 2 waits
for task 1:

```console
tasqx dep 2 1
```

When you finish or cancel task 1, task 2 comes back. `tasqx done 1` says so.

To see blocked tasks, use `tasqx list @blocked`. The
[dashboard](Dashboard-and-Live-View.md#tasqx-dashboard) shows them too.

### tasqx undep

Task 2 no longer waits for task 1:

```console
tasqx undep 2 1
```

### Building a chain

Split a large piece of work into steps, and put them in order:

```console
tasqx add Design the schema
tasqx add Write the migration
tasqx add Ship it
tasqx dep 2 1
tasqx dep 3 2
```

`tasqx next` now gives you one step at a time, in the right order. An agent that works
through [MCP](Connect-Your-Agent.md) sees the same order.

## tasqx pick

Short names: `p`, `fzf`.

Opens a full-screen list of your tasks. Read one, or start it.

| Command | What it does |
|---|---|
| `tasqx pick` | Shows the working set |
| `tasqx pick project:work` | Shows the tasks that match a [filter](Finding-Tasks.md#the-filter-language) |

<!-- fixture: pick -->
```text
 pick   @working   14 tasks · 1 overdue · 1 due today · ▶ #48 running

 TASKS                                                         by urgency
 ▸ #47 H Renew the TLS certificate for api.example.dev          ! overdue
         18.1  ·  1h estimate  ·  +ops  ·  due 2d ago  ·  infra
   #48 H Ship the v2 pricing page                                    ▶ 0s
```

| Key | What it does |
|---|---|
| `j`, `k` or the arrows | Move down and up. `g` and `G` go to the first and last task |
| `/` | Search. The letters only have to be in the right order: `wac` finds "Write API conformance tests" |
| `enter` | Read the task under its own row. `j` and `k` scroll the text, `esc` puts the list back |
| `s` | Start the task, from the list or while you read it |
| `?` | Show all keys |
| `q` | Leave |

The list follows your store: a change from another terminal or from an agent shows
within a few seconds, and you stay on the task you were on. When that task is no longer in
the list, the bottom line says so.

`s` is the only key that changes something. `esc` clears a search first, and leaves
after that.

`pick` needs a terminal. In a script, use `tasqx next` and `tasqx start`. Leaving
without starting a task exits 0. If no task matches, `pick` exits with 4.

## tasqx claim

Keeps a task for one agent, so that other agents leave it alone. You need this only
when [several agents](Several-Agents.md) work at the same time.

```console
tasqx claim 42 --holder builder-2
```

A claim ends by itself after 30 minutes. `--lease 2h` makes it two hours. The longest
is 24 hours. Claim the task again to make it last longer.

While the claim is there, for everyone else:

- `tasqx next` and `tasqx pick` skip the task.
- `claim`, `start`, `stop`, `done` and `cancel` exit with 5. The error names the
  holder and the time the claim ends. `--force-claim` goes on anyway, and the history
  records that.

`tasqx list` still shows the task. `tasqx list @claimed` shows every claimed task.

To work on a task you claimed under a name, give the name each time:

```console
tasqx start 42 --holder builder-2
```

Without `--holder`, the claim belongs to `user`, which is you in the terminal.

## tasqx release

Ends a claim before its time. `done` and `cancel` also end it.

```console
tasqx release 42 --holder builder-2
```

Only the holder can do this. Use `--force-claim` for a claim that a stopped agent left
behind. When a claim is past its time, anyone can release it.

## tasqx triage

If you or an agent finds new work halfway through a task, you can file it as a
**proposal**. A proposal is not in your lists until you accept it.

```console
tasqx add "Retry the flaky test" --triage --discovered-from 42
```

`--discovered-from` links the proposal to the task it was found on. To send the
tasks an agent adds to triage too, run `tasqx config set mcp.add_status triage`. When the
agent gives a task a status itself, the task keeps it.

`triage` lists the proposals, the oldest first:

<!-- fixture: triage -->
```console
$ tasqx triage
2 proposals in triage, oldest first — `tasqx accept|decline|duplicate <id>` settles one

  #62  Retry the flaky checkout e2e test
       2d ago · by claude-code 2.1 · found on #48 Ship the v2 pricing page
  #63  Cache the pricing API response
       yesterday · by claude-code 2.1 · found on #48 Ship the v2 pricing page
```

You cannot start or finish a proposal. First accept it, decline it, or mark it as a
duplicate.

## tasqx accept

Makes a proposal a normal task.

```console
tasqx accept 12
```

## tasqx decline

Cancels a proposal and keeps the reason as a note.

```console
tasqx decline 12 --reason "out of scope for this release"
```

## tasqx duplicate

Says that a proposal repeats another task. Here proposal 12 repeats task 7:

```console
tasqx duplicate 12 --of 7
```

The proposal is cancelled. Its notes, and the tasks that wait for it, move to task 7.

`tasqx undo` takes back `accept` and `decline`. It does not take back `duplicate`.
`tasqx reopen 12` puts the proposal back in triage, but its notes stay with task 7.

## tasqx git

Lets a task follow its pull request. tasqx does not contact GitHub. A script, a git
hook or a step in your CI tells it what happened:

```console
tasqx git event opened --branch task/42-pricing --pr https://github.com/acme/web/pull/7
tasqx git event merged --branch task/42-pricing --pr https://github.com/acme/web/pull/7 --sha 4f9c2e1
tasqx git event closed --branch fix-typo --pr https://github.com/acme/web/pull/8 --task 43
```

The task number comes from a branch name such as `task/42-pricing`. For another branch
name, use `--task`.

| Event | What it does |
|---|---|
| `opened` | Starts the task, if it is pending |
| `merged` | Finishes the task, if every check passed and nothing blocks it |
| `closed` | Adds a note |

If `merged` cannot finish the task, it stays open and a note says why. Send `merged`
again when that is solved.

The same event twice does no harm. It does not start a task you stopped, and it does
not finish a task you reopened.

`tasqx show 42` lists the branch, the pull request and the commit.
