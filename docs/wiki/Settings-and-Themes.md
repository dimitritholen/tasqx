# Settings and Themes

Settings live in a TOML file, but you never have to hand-edit it — every read
and write goes through a command, and there's a full-screen editor with live
theme preview.

Default output should be something you want to look at. Themes drive the
terminal and the HTML report from the same palette, and degrade honestly when
the terminal cannot keep up.

## tasqx config

| Command | What it does |
|---|---|
| `tasqx config list` | Every setting: value, source, default |
| `tasqx config get theme.name` | One resolved value |
| `tasqx config set theme.name gruvbox` | Write it (your file comments survive) |
| `tasqx config unset theme.name` | Back to the default |
| `tasqx config path` | Where config.toml lives |
| `tasqx config store` | Which task store you'd be writing to |
| `tasqx config edit` | Interactive full-screen editor |

Worth knowing:

- **Resolution order** is: command-line flag, then `$TASQX_*` environment
  variable, then `config.toml`, then the built-in default. `config list`'s
  SOURCE column names the layer that won, so "why is this setting on?" has a
  lookup, not a hunt.
- **`config edit`** opens an interactive screen — arrow through themes and
  watch the whole screen repaint in each one before anything is written. It
  needs a real terminal; scripts use `set`/`unset`.
- **`config store`** answers which SQLite file a command would actually write
  to, and why: through a running daemon, or in-process — including the case
  where your `$TASQX_DB` names a different file than the daemon serves, so
  the daemon was passed over.

### Every setting

`tasqx config list` prints these with their live value and source.

| Setting | Default | What it does |
|---|---|---|
| `theme.name` | `slate` | The terminal theme ([below](#tasqx-theme)). Also `--theme` and `$TASQX_THEME` |
| `dashboard.enabled` | `true` | A bare `tasqx` on a terminal opens the dashboard; `false` prints the list instead. `$TASQX_DASHBOARD` overrides it |
| `dashboard.panels` | `tasks,projects,burndown,pulse,effort,tokens,activity` | Which panels the dashboard draws, in tab order |
| `dashboard.refresh` | `auto` | `auto` re-reads on a timer, `manual` only on `r` |
| `dashboard.window` | `week` | The days the burndown and pulse cover when it opens (`week`, `14d`, `30d`); `w` cycles it |
| `tokens.enabled` | `false` | Lets the daemon attribute AI token use from local tool transcripts |
| `otlp.enabled` | `false` | Runs a local OTLP/HTTP receiver in the daemon for token telemetry |
| `otlp.port` | `4318` | The port it binds on 127.0.0.1 |
| `board.port` | `0` | The port `tasqx board` binds; `0` takes a free one each run, a fixed one keeps the board's token so a bookmark survives |
| `daemon.idle_timeout` | `0` | Minutes of idleness after which `tasqx daemon` exits; `0` stays up |
| `default_project` | none | Where a bare `tasqx add` files; kept in the store, set with `tasqx use` |
| `mcp.add_status` | `pending` | Status of a task added over MCP when the call names none; `triage` holds agent proposals until `tasqx accept` |
| `detail.time_format` | `both` | How `show` and the MCP task view write timestamps: `iso`, `relative` or `both` |
| `work.agent` | unset | The agent `tasqx work` launches without `--agent`: `claude` or `codex`. Unset, it asks once and remembers |
| `work.codex_hook_hint` | `true` | Whether `tasqx work` tells you how to trust its codex hook the next time codex skips it; set to `false` once it has |

## tasqx theme

| Command | What it does |
|---|---|
| `tasqx theme list` | Built-ins + your own theme files |
| `tasqx theme show nord` | Preview a theme's colors and roles |
| `tasqx theme set nord` | Persist the choice |

Built-ins: `slate` (the default), `slate-light`, `nord`, `gruvbox`, `dracula`,
`solarized`, `mono` — plus any theme file you drop in yourself. A one-off try
is `tasqx --theme dracula list`, and `$TASQX_THEME` sets it per environment.

`slate` and `slate-light` paint their own ground in the full-screen views: a
slate (or off-white) canvas, a mint band under the selected row and a key strip
along the bottom. Pick `slate-light` on a light terminal. The others draw on
your terminal's own background and are made for a dark one; `nord` was the default before `slate`.

### Themes

```console
$ tasqx theme list
  THEME
* slate
  slate-light
  nord
  gruvbox
  dracula
  solarized
  mono
```

The `*` marks the theme in effect. `tasqx theme show [name]` previews every
role, a sample drawn in it beside its colour and emphasis, plus the urgency
ramp's bands, rendered at your terminal's *real* capability. Set one
permanently:

```
# config.toml
[theme]
name = "gruvbox"
```

Drop a `.toml` in `$TASQX_CONFIG_DIR/themes/` and it appears in `theme list`
alongside the built-ins. It `extends` a built-in (`nord` when it names none)
and overrides only the roles it sets. A role takes `fg`, `bg`, `bold`, `dim`
and `underline`; `fg` and `bg` take a hex or a `[palette]` name:

```toml
# themes/mine.toml
extends = "slate"
[roles]
surface.selected = { fg = "#0c2424", bg = "#f4cf82" }
```

The `surface.*` roles are what the full-screen views paint: `surface.canvas`
(the ground and body text), `surface.selected` (the band under the selected
row), `surface.context` (the band under its facts), `surface.keys` (the key
strip) and `surface.key` (a key on it, read on the strip's background unless
it sets its own). Under a theme that paints no background the key strip is
`accent` keys over `muted` words, so recolouring those two recolours it.

The dashboard's charts have roles too. `chart.open` (open tasks), `chart.scope`
(the burndown's scope), `chart.done` (finished work) and `chart.time` (a length
of time) follow `project`, `tag`, `timer.active` and `tag` until a theme names
them. `heat.1` to `heat.4` are the activity steps, a quiet day to a busy one:
keep each clearly brighter than the last (or darker, on a light background),
and clear of the `surface.canvas` background, because steps too close together or
lost in it are drawn as `░▒▓█` instead.

> **Note** Capability is detected, not assumed. Windows Terminal gets the full
> palette from PowerShell, `cmd.exe` and the Anaconda prompt without any setup.
> Pipe tasqx into `cat` and the colour goes away; on a terminal without Unicode the block glyphs degrade to
> ASCII rather than emitting mojibake. `mono` is there for when you want that
> unconditionally.

> **Note** Width is detected too. `tasqx list` sizes its columns to what is
> actually in them and to the terminal it is printing into: a column no task
> fills — `DUE` on a store with no due dates — is not drawn at all, and the
> space goes to the titles. Through a pipe there is no width to detect, so the
> table lays out for a fixed 100 columns and two runs of the same store stay
> diffable.

Four environment variables override the detection:

| Variable | Effect |
|---|---|
| `NO_COLOR` | Set to anything: drop all colour, keep bold/underline. Wins over everything below. |
| `CLICOLOR_FORCE` | Set to anything but `0`: force colour even through a pipe — for `less -R` and CI logs. |
| `TASQX_FORCE_COLOR` | Set to anything: same as `CLICOLOR_FORCE`, scoped to tasqx. |
| `COLUMNS` | How many columns wide to lay tables out. Beats both the terminal's own answer and the piped default — for a multiplexer that misreports its size, or to pin the width of captured output. Clamped to 40–160. |

## Shell completion

Tab completion for bash, zsh, fish, elvish and PowerShell — the same five
shells on Linux, macOS and Windows. It completes more than most tools: verbs,
flags, value sets, file paths, *your actual task ids*, project and tag names,
the capture sugar (`+tag`, `project:x`, `!high`) and the whole filter grammar.

### tasqx completions

Completion isn't on after install unless Homebrew installed tasqx. Turn it
on by adding one line to your shell's startup file. `tasqx completions <shell>`
prints that line, so for bash this is the whole setup:

```console
tasqx completions bash >> ~/.bashrc
```

| Command | What it does |
|---|---|
| `tasqx completions <shell>` | print the line for your startup file |
| `tasqx completions bash >> ~/.bashrc` | add it, for bash |

tasqx never edits the file itself. With no shell named, it reads `$SHELL`.
This is where each line belongs.

bash, in `~/.bashrc`:

```console
source <(TASQX_COMPLETE=bash tasqx)
```

zsh, in `~/.zshrc`, after your `compinit` line:

```console
source <(TASQX_COMPLETE=zsh tasqx)
```

fish, in `~/.config/fish/completions/tasqx.fish`:

```console
TASQX_COMPLETE=fish tasqx | source
```

elvish, in `~/.elvish/rc.elv`:

```console
eval (E:TASQX_COMPLETE=elvish tasqx | slurp)
```

PowerShell, in `$PROFILE`:

```console
$env:TASQX_COMPLETE = "powershell"; tasqx | Out-String | Invoke-Expression; Remove-Item Env:\TASQX_COMPLETE
```

### Platform notes

**zsh:** the line must come *after* `compinit` runs. Earlier, zsh prints
`command not found: compdef`, registers nothing, and carries on at exit 0.
oh-my-zsh and prezto run `compinit` for you; a hand-written `.zshrc` may not.

**Windows:** no Windows shell sets `$SHELL`, so name the shell, and let
PowerShell expand its own profile path — `$PROFILE` is a PowerShell variable,
not an environment variable, and it differs between Windows PowerShell 5.1,
PowerShell 7 and the ISE:

```console
tasqx completions powershell >> $PROFILE
```

And PowerShell must be *allowed* to run your profile at all: a stock Windows
client ships with execution policy `Restricted`, which silently never runs it.
`Get-ExecutionPolicy` tells you; `Set-ExecutionPolicy -Scope CurrentUser
RemoteSigned` is the minimum that does.

**cmd.exe** can't be completed by any program (that's cmd, not tasqx), and
**nushell** completes external commands through its own mechanism that tasqx
can't activate yet. Any other shell is refused, naming the five above.

### How it behaves

- **Task ids come with their titles** in zsh, fish and PowerShell (bash and
  elvish can only show bare ids — their completion protocol has nowhere to
  put a title; that is upstream's protocol, not a tasqx setting).
- The id menu shows *every* task by urgency, not just open ones — `reopen` and
  `why` need the closed ones.
- An alias only surfaces when no canonical name claims the prefix: `ls<TAB>`
  gives `ls`, `mod<TAB>` gives `modify`.

### Before you switch it on

The activation variable is `TASQX_COMPLETE`, deliberately not the generic
`COMPLETE` that clap tools usually take. The protocol cannot tell a callback
from a real command: with a recognised shell name in that variable,
`tasqx add -- "a real task"` writes nothing, exits 0, and does not add the
task. A tasqx-specific name makes that state improbable rather than
impossible, so do not export it by hand. `COMPLETE` on its own does nothing to
tasqx.

A Tab press READS your store — through a running daemon if there is one,
otherwise the SQLite file opened read-only — inside a 150 ms budget. If
anything fails, you get no candidates rather than an error smeared across the
line you're typing. That read leaves `tasks.db-shm` and `tasks.db-wal` beside
your store: SQLite's doing, and an ordinary `tasqx list` creates the same two
and removes them again. Your database is never altered by a Tab press — no
migration, not a byte. `TASQX_NO_COMPLETE_LOOKUP=1` turns the store lookups
off; verbs, flags and value sets still complete.
