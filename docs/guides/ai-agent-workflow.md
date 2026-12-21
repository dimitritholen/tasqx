# Working with an AI agent

How to let an agent plan its work in tasqx, do it task by task, and remember it in the
next session. First [connect your agent](../wiki/Connect-Your-Agent.md).

## What you do

Ask for it in your own words. For example:

> Split this feature into tasks in tasqx, in the project myapp. Then do them one by one.

The agent makes the tasks. You see them in `tasqx list`, on the
[board](../wiki/Dashboard-and-Live-View.md#tasqx-board) or in the
[desktop app](../wiki/Desktop-App.md), while the agent works. You can change a task at
any moment.

When you come back later, ask:

> Where were we?

## The loop an agent runs

1. **It picks a task.** `tasqx_next` gives the most urgent one that can start.
2. **It reads before it starts.** `tasqx_get_task` with `brief: true` gives the task, how
   the tasks before it ended, and what memory says about it.
3. **It starts.** `tasqx_start_task` starts the timer. With more agents, `claim: true`
   keeps the others away.
4. **It writes down what it decides.** `tasqx_annotate_task` puts a note on the task. The
   next session can find it.
5. **It finishes.** `tasqx_complete_task` names the checks it proved, and gets back which
   tasks can start now.

### Say when a task is done

Put [checks](../wiki/Adding-and-Editing-Tasks.md#tasqx-check) on a task. A check is one
sentence that must be true at the end. The agent marks each one as passed or failed, and
says how it knows.

tasqx does not test a check itself. If a task is finished with an open check,
`tasqx report --outcomes` counts it.

## Give the agent memory

Your project may already have documents with decisions. Put them in memory:

```console
tasqx memory import docs/
```

This reads the `.md` files in that folder, but not in the folders inside it. Run it for
each folder that has documents.

From then on the agent finds them when it reads a task, and with `tasqx_search_memory`
at any time. The notes on tasks are searched too.

A rule that the agent must always know can be a
[standing document](../wiki/Memory.md#standing-docs). It gets those at the start of each
session.

## Shelling out: always spell the verb

Some agents run commands in a terminal instead. They must write `tasqx list`, and never
only `tasqx`. In a terminal, `tasqx` alone opens the dashboard and waits for a key. An
agent does not press one, so it hangs.

You can switch the dashboard off for an agent with an environment variable:

```console
export TASQX_DASHBOARD=false
```

`tasqx` alone then prints the list.

## Read how the last run went

```console
tasqx report --outcomes project --since -30d
```

This shows how often finished work was opened again, what it cost in tokens, and how
many tasks have no note. An agent can read the same with `tasqx_report` and
`action: "outcomes"`.

## Safety properties you get for free

- **You can see everything it did.** `tasqx history 12` shows each change to task 12.
- **It cannot delete a task.** It can only cancel one, and you can reopen it.
- **It does not write over your change.** If you change a field of a task while the agent
  is changing it, the agent gets an error and reads the task again.
- **It can work read-only.** Connect it
  [without write access](../wiki/Connect-Your-Agent.md#connect-a-tool-by-hand), and it
  does not see the tools that write.
