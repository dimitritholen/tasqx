# Settings and themes

Change how tasqx looks and works. You can do it on a screen, or with a command.

## tasqx config

The easiest way is the screen:

```console
tasqx config edit
```

Use the arrows to move and `enter` to change a setting. When you move through the
themes, the screen shows each one before you choose it. `esc` leaves. The keys for
[sync](Syncing-Between-Machines.md#config-edit-s-sync-section) are on this screen too.

With commands:

| Command | What it does |
|---|---|
| `tasqx config list` | Shows every setting, its value and where it comes from |
| `tasqx config describe theme.name` | Explains one setting |
| `tasqx config get theme.name` | Prints one value |
| `tasqx config set theme.name gruvbox` | Changes one |
| `tasqx config unset theme.name` | Goes back to the default |
| `tasqx config path` | Prints where `config.toml` is |
| `tasqx config store` | Prints which task file is used, and why |

`config set` keeps the comments in your file.

A setting can come from more than one place. An option on the command line wins. Then
comes an environment variable, then `config.toml`, then the default. The SOURCE column
of `config list` says which one it was.

### Every setting

| Setting | Default | What it does |
|---|---|---|
| `theme.name` | `slate` | The [theme](#tasqx-theme). `--theme` and `TASQX_THEME` do the same |
| `default_project` | none | Where `tasqx add` puts a task. Set it with [`tasqx use`](Projects.md#tasqx-use) |
| `dashboard.enabled` | `true` | With `false`, `tasqx` alone prints the list and does not open the dashboard. `TASQX_DASHBOARD` does the same |
| `dashboard.panels` | all seven | Which panels the dashboard has, and their order. The default is `tasks,projects,burndown,pulse,effort,tokens,activity` |
| `dashboard.refresh` | `auto` | With `manual`, the dashboard refreshes only when you press `r` |
| `dashboard.window` | `week` | How many days the charts show at first: `week`, `14d` or `30d` |
| `detail.time_format` | `both` | How a time is written: `iso`, `relative` ("2 hours ago") or `both` |
| `work.agent` | not set | The agent [`tasqx work`](Several-Agents.md#tasqx-work) starts: `claude` or `codex` |
| `work.codex_hook_hint` | `true` | Whether `tasqx work` still has to tell you how to trust its Codex hook |
| `mcp.add_status` | `pending` | With `triage`, a task that an agent adds without a status waits for [your answer](Working-on-Tasks.md#tasqx-triage) |
| `tasks.stalled_after` | `24h` | After how long an active task counts as [without progress](Finding-Tasks.md#tasks-without-progress): `90m`, `24h` or `3d`. `off` or `0` is never |
| `tokens.enabled` | `false` | Lets the daemon [count tokens](../guides/token-accounting.md) from agent logs |
| `otlp.enabled` | `false` | Lets the daemon receive token counts from an agent |
| `otlp.port` | `4318` | The port for that |
| `board.port` | `0` | The port of [`tasqx board`](Dashboard-and-Live-View.md#tasqx-board). `0` takes a free one each time |
| `daemon.idle_timeout` | `0` | After how many quiet minutes the [daemon](The-Daemon.md) stops. `0` is never |
| `sync.automatic` | `false` | Lets the daemon [sync by itself](Syncing-Between-Machines.md#sync-by-itself) |

## tasqx theme

| Command | What it does |
|---|---|
| `tasqx theme list` | Lists the themes. `*` marks yours |
| `tasqx theme show nord` | Shows the colours of a theme |
| `tasqx theme set nord` | Chooses a theme |
| `tasqx --theme dracula list` | Uses a theme for one command |

### Themes

<!-- fixture: theme-list -->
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

- **`slate`** is the default. It paints its own dark background on full screens.
- **`slate-light`** does the same with a light background. Use it in a light terminal.
- **`nord`, `gruvbox`, `dracula` and `solarized`** use the background of your terminal.
  They are made for a dark one.
- **`mono`** has no colours.

The HTML report uses your theme too.

### Your own theme

Make a file in the folder `themes`, next to `config.toml`. Its name is the name of the
theme. It starts from a theme you name, and changes only what you write down:

```toml
# themes/mine.toml
extends = "slate"
[roles]
surface.selected = { fg = "#0c2424", bg = "#f4cf82" }
```

Each line changes one role. You can set `fg`, `bg`, `bold`, `dim` and `underline`.
`tasqx theme show mine` lists every role, drawn in its own colours.

| Roles | What they colour |
|---|---|
| `surface.canvas` | The background and the normal text of a full screen |
| `surface.selected`, `surface.context` | The line under the cursor, and the details below it |
| `surface.keys`, `surface.key` | The bar with keys at the bottom, and a key in it |
| `chart.open`, `chart.scope`, `chart.done`, `chart.time` | The lines and bars in the charts |
| `heat.1` to `heat.4` | The activity squares, from a quiet day to a busy one |

### Colour and width

tasqx looks at what your terminal can do. In a pipe it uses no colour. You can change
that with an environment variable:

| Variable | What it does |
|---|---|
| `NO_COLOR` | Never uses colour. This one wins |
| `CLICOLOR_FORCE` | Uses colour in a pipe too, for example with `less -R` |
| `TASQX_FORCE_COLOR` | The same, only for tasqx |
| `COLUMNS` | How wide a table is, from 40 to 160. In a pipe the default is 100 |

A table leaves out a column that is empty for every task.

## Shell completion

Press `tab` to finish a command, an option, a task number, a project, a tag or a filter.
It works in bash, zsh, fish, elvish and PowerShell.

### tasqx completions

Homebrew turns completion on for you. Otherwise you add one line to the file your shell
reads when it starts. tasqx prints the line. It does not change the file.

```console
tasqx completions bash
```

Add the line for your shell, and open a new terminal.

bash, in `~/.bashrc`:

```console
source <(TASQX_COMPLETE=bash tasqx)
```

zsh, in `~/.zshrc`, after the line with `compinit`:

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

PowerShell, in the file that `$PROFILE` names:

```console
$env:TASQX_COMPLETE = "powershell"; tasqx | Out-String | Invoke-Expression; Remove-Item Env:\TASQX_COMPLETE
```

You can let PowerShell add it for you:

```console
tasqx completions powershell >> $PROFILE
```

### Platform notes

**zsh says `command not found: compdef`.** The line stands before `compinit`. Move it
down.

**PowerShell does nothing.** Windows may not allow your profile to run. This allows it
for you:

```console
Set-ExecutionPolicy -Scope CurrentUser RemoteSigned
```

**cmd.exe and nushell** are not supported.

### How it behaves

zsh, fish and PowerShell show the title of a task next to its number. bash and elvish
show only the number.

Pressing `tab` reads your task file and never changes it. If that takes too long, you
get no suggestions. To leave your tasks out of the suggestions, set
`TASQX_NO_COMPLETE_LOOKUP=1`.

### Before you switch it on

Do not set `TASQX_COMPLETE` for your whole shell, for example with `export`. While it
is set, tasqx thinks that every command is a question from your shell. `tasqx add` then
adds nothing.
