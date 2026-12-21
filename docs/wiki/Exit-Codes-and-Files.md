# Exit codes and files

For scripts: the number a command ends with. And where tasqx keeps your tasks and
settings.

## Exit codes

<!-- generated: exit-codes -->

## Where your data lives

All your tasks, notes and documents are in one file, `tasks.db`. It is a SQLite
database.

| System | Where `tasks.db` is |
|---|---|
| Windows | `%APPDATA%\tasqx\tasqx\data\tasks.db` |
| Linux | `~/.local/share/tasqx/tasks.db` |
| macOS | `~/Library/Application Support/dev.tasqx.tasqx/tasks.db` |

This command prints the file you use now:

```console
tasqx config store
```

Your settings are in `config.toml`. Your own themes are in the folder `themes` next to
it. `tasqx config path` prints where that is.

You can put things somewhere else:

| Variable | What it changes |
|---|---|
| `TASQX_DB` | The task file |
| `TASQX_CONFIG_DIR` | The folder of `config.toml` and `themes` |
| `TASQX_SOCK` | The address of the [daemon](The-Daemon.md#socket-addresses) |

To try something without touching your own tasks, set `TASQX_DB` to a new file:

```console
TASQX_DB=test.db tasqx list
```

In PowerShell, run `$env:TASQX_DB = "test.db"` first.

To make a copy of your tasks, use [`tasqx export`](Import-and-Export.md).
