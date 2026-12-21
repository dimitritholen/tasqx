# A task manager for you and your coding agent

Your tasks, notes and decisions are in one SQLite file on your own disk. You use
the terminal or the desktop app. Claude Code, Codex CLI, Gemini CLI and other MCP
clients work on the same list. No account, no cloud.

<!-- open: start -->

<!-- open: start-task -->

## Your first task

1. Create a project. The first one becomes your default.

   <!-- fixture: first-init -->
   ```console
   $ tasqx init work
   ```

2. Add a task. Due date, priority and tag go inside the title.

   <!-- fixture: first-add -->
   ```console
   $ tasqx add "Ship the pricing page due:friday !high +web"
   ```

3. Ask what to do now.

   <!-- fixture: first-next -->
   ```console
   $ tasqx next
   ```

4. Finish it.

   <!-- fixture: first-done -->
   ```console
   $ tasqx done 1
   ```

<!-- close -->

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

Finds Claude Code, Codex CLI and Gemini CLI on your PATH, registers the MCP server
and installs the skills. [Any other client](../wiki/Connect-Your-Agent.md#tasqx-mcp)
takes one block of JSON.

<!-- close -->

<!-- close -->

## Read next

| If you want to | Read |
|---|---|
| Give your agent access | [Connect your agent](../wiki/Connect-Your-Agent.md) |
| Use a window instead of the terminal | [Desktop app](../wiki/Desktop-App.md) |
| Know every command and option | [Commands](commands.md) |
| Ask precise questions of your list | [Filter grammar](filters.md) |
| Say "friday" or "every 3 days" | [Dates and reminders](../wiki/Dates-Reminders-and-Recurrence.md) |
| Use the same tasks on two machines | [Sync between machines](../wiki/Syncing-Between-Machines.md) |
