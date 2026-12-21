<div align="center">

<!-- Logo slot: the one picture this README shows (D290). GitHub picks the
     lockup that matches the reader's colour scheme. -->
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/tasqx-lockup-on-dark.svg">
  <img src="docs/brand/tasqx-lockup-on-light.svg" alt="tasqx" width="380">
</picture>

**Your AI coding agent, finishing work correctly.**

A local-first task manager with a built-in MCP server and memory.
One binary, one SQLite file on your disk. No account, no cloud.

[Latest release](https://github.com/dimitritholen/tasqx/releases/latest) · [Quick guide](#quick-guide) · [Documentation](https://dimitritholen.github.io/tasqx/) · [Wiki](docs/wiki/Home.md) · [License: FSL-1.1-MIT](LICENSE.md)

</div>

An agent that starts a task cold redoes work it finished last week, forgets
what the previous session decided, and reports "done" with nothing to show for
it. tasqx fixes that for Claude Code, Codex CLI, Gemini CLI and any other MCP
client. It gives the agent a backlog in the right order, a memory it can search,
a briefing before each task and a checklist that says what done means. You get
a fast terminal task manager over the same file.

## Why tasqx

### Your agent knows what to do next

`tasqx next` picks the one task to do now from priority, due date and
urgency, and a task that waits on another stays out of the way until its
prerequisite is done. Over MCP, the `@working` filter shows an agent only work
it can start, and `tasqx_complete_task` names the tasks a completion unblocked,
so the agent has its next step without re-reading the backlog.

### It remembers what was decided

`tasqx memory import` reads a folder of markdown (ADRs, notes, guides) into a
local index, and every note an agent writes on a task lands in the same index.
`tasqx memory search` matches by meaning and by words at once. The embedding
model is compiled into the binary, so search downloads nothing and works
offline (DESIGN.md D196). What one session decided is there for the next.

### Every task starts with a brief

`tasqx brief` (MCP: `tasqx_get_task` with `brief: true`) is the one read an agent makes before
it starts: the task, what each prerequisite concluded when it was finished,
and the memory that matches the task. The agent starts with the context a
colleague would hand over, not a blank page.

### "Done" has to be proven

A task carries acceptance checks, each marked with the evidence that proved
it, and a completion counts as proven only when every check passed.
`tasqx report --outcomes` then asks whether finished work stayed finished:
rework, time over estimate, undocumented completions, work forced past a
blocker, and the tokens it all cost, each rate beside the count it rests on.

### Local, fast and yours

Your tasks and memory are one SQLite file on your disk, with no account and no
network on the hot path. On a 5,000-task store, the warm MCP `tasqx_next`
answers in about 2.5 ms (measured for DESIGN.md D272). The MCP server is
read-only unless you grant `--scope write`, and the HTML report makes zero
external requests. Seven built-in themes style the terminal and the report.
CI runs the suite on Linux, Windows and macOS for every pull request. Syncing
between machines is optional, through a folder or your own R2 bucket.

## Quick guide

### 1. Install

macOS and x86-64 Linux with Homebrew:

```console
brew install dimitritholen/tasqx/tasqx
```

Naming the formula in full taps the repository and trusts that one formula,
which Homebrew 6 requires of every third-party tap. If you tapped it with
`brew tap dimitritholen/tasqx` and want to install by the short name, trust it
first:

```console
brew trust --formula dimitritholen/tasqx/tasqx
```

Windows with Scoop:

```console
scoop bucket add tasqx https://github.com/dimitritholen/scoop-tasqx
scoop install tasqx
```

No package manager? The installer scripts fetch the latest GitHub release.
Linux and macOS:

```console
curl -fsSL https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.sh | sh
```

Windows PowerShell (the first statement lets older PowerShell negotiate TLS):

```console
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; irm https://raw.githubusercontent.com/dimitritholen/tasqx/main/install.ps1 | iex
```

Prebuilt binaries are on the [Releases page](https://github.com/dimitritholen/tasqx/releases).
Building from source needs Rust 1.95 or newer:
`cargo install --path crates/tasqx-cli --force` in a clone. Checksums, flags
and what the scripts promise are in the
[install fine print](docs/wiki/Getting-Started.md#install-fine-print).

#### The desktop app

Tasqx Desktop is a window over the same tasks. It needs the CLI from above, with
`tasqx daemon` running; without it the app shows Offline. Take one file from the
[latest release](https://github.com/dimitritholen/tasqx/releases/latest):

| System | File |
|---|---|
| Windows (x64) | `tasqx-desktop-<version>-windows-x64-setup.exe` |
| macOS (Apple silicon) | `tasqx-desktop-<version>-macos-arm64.dmg` |
| Linux (x64) | `tasqx-desktop-<version>-linux-x64.deb`, `.rpm` or `.AppImage` |

The installers are not signed, so your system warns about them. On Windows
choose **More info**, then **Run anyway**. On macOS close the message, then
choose **Open Anyway** under System Settings, Privacy & Security. The steps are
in [Getting Started](docs/wiki/Getting-Started.md#the-desktop-app).

### 2. Connect your agent

One command registers the MCP server with each of Claude Code, Codex CLI and
Gemini CLI that it finds, and installs the `tasqx-workflow` skill (and, for
Claude Code, the `retro` skill):

```console
tasqx setup
```

Or register the server by hand, one line per tool:

```console
claude mcp add --scope user tasqx -- tasqx mcp serve --scope write
codex mcp add tasqx -- tasqx mcp serve --scope write
gemini mcp add --scope user tasqx tasqx -- mcp serve --scope write
```

Any other MCP client takes this shape in its config:

```json
{
  "mcpServers": {
    "tasqx": { "command": "tasqx", "args": ["mcp", "serve", "--scope", "write"] }
  }
}
```

A bare `tasqx mcp serve` is read-only; `--scope write` lets the agent add,
complete and remember. [`tasqx setup`](docs/wiki/AI-Agents-and-Automation.md#tasqx-setup)
and [every MCP tool](docs/wiki/AI-Agents-and-Automation.md#tasqx-mcp) are on the
AI Agents and Automation page.

### 3. Everyday commands

```console
tasqx init work                                   # create a project
tasqx add Ship the release notes due:friday +docs '!high'
tasqx next                                        # the one task to do now
tasqx list                                        # the working set
tasqx brief 1                                     # what to know before starting #1
tasqx done 1                                      # finish it
tasqx memory import README.md                     # index a markdown file, or a folder of them
tasqx memory search release process               # find a decision again
```

Every verb answers `-h` with examples, and `tasqx manual` is the full guide in
your terminal. [Memory](docs/wiki/Memory.md#tasqx-memory-search) and
[Getting Started](docs/wiki/Getting-Started.md#the-whole-loop-is-four-commands)
go further.

## Learn more

The [documentation site](https://dimitritholen.github.io/tasqx/) is the guide
`tasqx docs` opens offline. The [wiki](docs/wiki/Home.md) covers every command
and says plainly [what tasqx does not do yet](docs/wiki/Home.md#honest-edges).
The worked guides each end with commands you can paste:

- [Driving tasqx from an AI agent](docs/guides/ai-agent-workflow.md)
- [Giving an agent memory in any client](docs/guides/agent-starter-prompt.md)
- [A self-improving agent](docs/guides/self-improving-agent.md)
- [Feature development](docs/guides/feature-development.md)
- [Personal task management](docs/guides/personal-gtd.md)
- [Standups and reports](docs/guides/standup-reporting.md)
- [Token accounting](docs/guides/token-accounting.md)
- [Writing a connector](docs/guides/writing-a-connector.md)

Contributing? [`CONTRIBUTING.md`](CONTRIBUTING.md) covers building and the
gates, [`DESIGN.md`](DESIGN.md) is the spec and its decision log, and
[`CHANGELOG.md`](CHANGELOG.md) says what changed in each version.

## License

[FSL-1.1-MIT](LICENSE.md): use tasqx for any purpose except a Competing Use,
which [the license](LICENSE.md#permitted-purpose) defines as making it available
to others in a commercial product or service that substitutes for it, or for
another product or service its licensor offers using it. Every
release becomes plain MIT two years after it ships.
