# A task manager for you and your coding agent

Your tasks, notes and decisions are in one SQLite file on your own disk. You use
the terminal or the desktop app. Claude Code, Codex CLI, Gemini CLI and other MCP
clients work on the same list. No account, no cloud.

<!-- open: acts -->

[Install tasqx](../wiki/Getting-Started.md)
[Connect your agent](../wiki/Connect-Your-Agent.md)

<!-- close -->

<!-- open: session -->

## Your first task

1. <!-- fixture: first-init -->
   ```console
   $ tasqx init work
   ```

   A project called **work**. New tasks go here unless you name another.

2. <!-- fixture: first-add -->
   ```console
   $ tasqx add 'Ship the pricing page due:friday !high +web'
   ```

   Saved as task **#1**. `due:friday`, `!high` and `+web` became its due date,
   its priority (**H**) and a tag. The bar and the number beside it say how
   urgent it is, from its priority, due date and age.

3. <!-- fixture: first-next -->
   ```console
   $ tasqx next
   ```

   The most urgent task you can work on now, and the two commands you would
   type next: start its clock, or ask why it comes first.

4. <!-- fixture: first-done -->
   ```console
   $ tasqx done 1
   ```

   Finished today. It leaves your open list, and its history stays in the file.

<!-- close -->

<!-- open: facts -->

## One file on your disk

Tasks, notes and the decisions you record are in a single SQLite file. There is
no account and no server.

Want the same list on a second machine?
[Sync between machines](../wiki/Syncing-Between-Machines.md) when you choose to.

## Your agent works on the same list

tasqx speaks MCP. Your coding agent reads the backlog, takes a task, notes what
it did and closes it, while you watch the same list in the terminal or the
desktop app.

- Claude Code
- Codex CLI
- Gemini CLI
- Any MCP client

## Memory and briefs

Decisions you write down stay findable. Before an agent starts a task it reads a
brief: the task, what blocks it, its checklist and the notes that matter.

<!-- fixture: memory-search -->
```console
$ tasqx memory search release canary
```

<!-- close -->

<!-- open: start -->

<!-- open: start-install -->

## Install

<!-- open: tabs -->

### Homebrew

```console
brew install dimitritholen/tasqx/tasqx
```

macOS and x86-64 Linux. On 64-bit ARM Linux, use the script.

### Scoop

```console
scoop bucket add tasqx https://github.com/dimitritholen/scoop-tasqx
scoop install tasqx
```

Windows.

### Script

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh
```

macOS and Linux. The PowerShell line for Windows is on
[the Install page](../wiki/Getting-Started.md#with-the-installer-script).

### Desktop app

Installers for Windows, macOS on Apple silicon and Linux are on the
[releases page](https://github.com/dimitritholen/tasqx/releases). They are not
signed, so [your system asks before it opens them](../wiki/Desktop-App.md#the-first-start).

<!-- close -->

<!-- close -->

<!-- open: start-agent -->

## Connect your agent

```console
tasqx setup
```

This connects Claude Code, Codex CLI and Gemini CLI, if they are on your computer.
[For any other tool](../wiki/Connect-Your-Agent.md#connect-a-tool-by-hand) you add one
block of JSON to its settings.

<!-- close -->

<!-- close -->

## Read next

| If you want to | Read |
|---|---|
| Give your agent access | [Connect your agent](../wiki/Connect-Your-Agent.md) |
| Use a window instead of the terminal | [Desktop app](../wiki/Desktop-App.md) |
| Know every command and option | [Commands](commands.md) |
| List only some of your tasks | [Filters](filters.md) |
| Write "friday" or "every 3 days" | [Dates and reminders](../wiki/Dates-Reminders-and-Recurrence.md) |
| Use the same tasks on two machines | [Sync between machines](../wiki/Syncing-Between-Machines.md) |
