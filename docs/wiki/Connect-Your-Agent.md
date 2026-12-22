# Connect your agent

Let Claude Code, Codex or another AI tool read and change your tasks. The agent uses the
same tasks as you, in the same file, with the same rules.

## tasqx setup

```console
tasqx setup
```

This opens a list of what can be installed. `space` ticks an item, `enter` installs what
is ticked, and `q` leaves. Restart your AI tool after it.

It looks for `claude`, `codex` and `gemini` on your computer. For each one it finds, you
can install:

| Item | What it does |
|---|---|
| `mcp` | Connects the tool to tasqx. The agent can then read and change tasks |
| `tasqx-workflow` | A skill: instructions that teach the agent when to use tasqx |
| `retro` | A skill that looks back at the work of a session. Only for Claude Code |

You can also do it without the screen:

| Command | What it does |
|---|---|
| `tasqx setup --list` | Shows what is installed, and changes nothing |
| `tasqx setup --yes` | Installs everything that is missing |
| `tasqx setup --only mcp` | Installs one item. You can repeat `--only` |
| `tasqx setup --yes --force` | Also replaces a skill you changed yourself |

The items for Codex and Gemini start with the name of the tool: `codex:mcp`,
`gemini:tasqx-workflow`.

If a step fails, setup says which one, and why. You can run it again.

After an update of tasqx, run `tasqx setup --list`. An item that says `differs` has an
older skill, or one you changed. Setup leaves it alone, unless you tick it or use
`--force`.

### Where setup puts things

Setup asks each tool to add tasqx itself, with `claude mcp add`, `codex mcp add` or
`gemini mcp add`. It does not edit their settings files. The skills go in the folder
`skills` inside `~/.claude`, `~/.codex` or `~/.gemini`.

## tasqx mcp

MCP is how AI tools connect to other programs. tasqx has an MCP server inside. Your AI
tool starts it, so you do not have to.

| Command | What it does |
|---|---|
| `tasqx mcp serve` | Starts the server. The agent can only read |
| `tasqx mcp serve --scope write` | Starts the server. The agent can also change things |
| `tasqx mcp instructions` | Shows the text that the server gives an agent at the start |
| `tasqx mcp selftest` | [Checks](#checking-your-client) that AI tools can work with the server |

### Connect a tool by hand

For the three tools that setup knows, these commands do the same as its `mcp` item:

```console
claude mcp add --scope user tasqx -- tasqx mcp serve --scope write
codex mcp add tasqx -- tasqx mcp serve --scope write
gemini mcp add --scope user tasqx tasqx -- mcp serve --scope write
```

Most other tools have a settings file for MCP servers. Add this:

```json
{
  "mcpServers": {
    "tasqx": { "command": "tasqx", "args": ["mcp", "serve", "--scope", "write"] }
  }
}
```

Leave out `"--scope", "write"` for an agent that may only read. It then does not see the
tools that write.

### What an agent can do

Sixteen tools.

Six reads: `next`, `list_tasks`, `get_task`, `search_memory`, `report`, `browse`.

Ten writes: `add_task`, `start_task`, `complete_task`, `modify_task`, `annotate_task`,
`work`, `memory`, `note`, `project`, `remove` (all prefixed `tasqx_`).

[The MCP server](../site/mcp.md) explains each tool. These are the ones an agent uses
most:

- **`tasqx_next`** gives the task to do now. With `resume: true` it also lists the tasks
  that are running, and the last ones somebody wrote a note on. When active tasks are
  [without progress](Finding-Tasks.md#tasks-without-progress), it names them and says
  whose they are and which tools finish or stop the agent's own.
- **`tasqx_get_task`** with `brief: true` gives everything to read before the work: the
  task, what it waits for, how those tasks ended, and what
  [memory](Memory.md) says about it.
- **`tasqx_add_task`** adds a task. `checks` and `depends_on` add its checks and
  dependencies at the same time.
- **`tasqx_start_task`** starts the timer. With `claim: true` it also
  [claims](Several-Agents.md) the task, so no other agent takes it.
- **`tasqx_complete_task`** finishes a task, and says which tasks can start now.
- **`tasqx_search_memory`** searches your documents and the notes on tasks.

No tool deletes many things at once. Everything that is gone for good is in
`tasqx_remove`, so your AI tool can ask you before it uses that one.

### What the agent is told at the start

When an agent connects, the server sends a short text: how to work with tasks, and your
[standing documents](Memory.md#standing-docs). See it with:

```console
tasqx mcp instructions --scope write
```

The text is at most 2,800 bytes. If not all standing documents fit, it says how many are
left out and how to read them.

The documents are those of the project you work in. tasqx takes the project from the git
folder, or else your default project.

Some tools do not show this text to the agent. For those there is a prompt named
`session` with the same text. In Claude Code you type `/mcp__tasqx__session`.

### Have an agent's tasks wait for you

An agent often finds more work while it is busy. You can let those tasks wait until you
have looked at them:

```console
tasqx config set mcp.add_status triage
```

A task does not wait when the agent gives it a status itself. Answer the others with
[`tasqx triage`](Working-on-Tasks.md#tasqx-triage).

### Use fewer tools

Some AI tools send the whole list of tools with each message. This gives them ten tools:

```console
tasqx mcp serve --scope write --tools core
```

The other six still work when the agent calls them.

Older releases had more, smaller tools. Their old names still work. `--legacy-tools`
adds thirty-five of them to the list.

### Checking your client

```console
tasqx mcp selftest
tasqx mcp selftest --client codex
```

This takes one task through the server, from add to done, in a temporary task file. Then
it compares the tools with what is known about Claude Code, Codex, Gemini CLI and
Cursor. It does not start those programs, and does not touch your own tasks.

| Column | What it says |
| --- | --- |
| `RESULT` | `pass`, `fail`, or `unknown` when this tool was never tested |
| `SCHEMAS` | Whether the tool accepts the list of tools |
| `LOOP` | Whether the task was finished |
| `INSTRUCTIONS` | Whether the text at the start reaches the agent |
| `TESTED` | When it was last tested with the real program |

`pass` means that nothing known is in the way. It does not say that the tool on your
computer is connected. `tasqx setup --list` says that.

The [exit code](Exit-Codes-and-Files.md) is 1 when a client fails.

### Seeing the changes of an agent

The server works in the task file itself, so it does not need the
[daemon](The-Daemon.md). If a daemon runs, `tasqx watch`, `tasqx board` and the desktop
app show what an agent changes within about half a second.

### Next

- [Working with an AI agent](../guides/ai-agent-workflow.md): a good way of working.
- [Starter prompt](../guides/agent-starter-prompt.md): text for your `CLAUDE.md` or
  `AGENTS.md`.
- [Several agents](Several-Agents.md): more than one agent on the same tasks.

## tasqx api

Sends one JSON request to tasqx, and prints one JSON answer. For scripts and programs.

```console
echo '{"tasqx":"1","method":"task.list","params":{"filter":"@working"}}' | tasqx api
```

[The JSON API](../site/api.md) lists every method. `token.add`, for example, adds token
counts to a task, as [`tasqx tokens add`](../guides/token-accounting.md#tasqx-tokens)
does.

The exit code says how it went: `0` it worked, `1` something failed inside tasqx or the
task file did not open, `2` the request was wrong, `4` not found, `5` conflict, `6` this
API version is not supported.
