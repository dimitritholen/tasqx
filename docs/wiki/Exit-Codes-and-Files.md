# Exit codes and files

What a script can rely on: the number a command exits with, and where tasqx keeps
its files.

## Exit codes

<!-- generated: exit-codes -->

## Where your data lives

| What | Where |
|---|---|
| Store | `$TASQX_DB` if set, else the platform data dir: `%APPDATA%\tasqx\tasqx\data\tasks.db` on Windows (the doubled segment is what the `directories` crate produces from organization + application), `~/.local/share/tasqx/tasks.db` on Linux, `~/Library/Application Support/dev.tasqx.tasqx/tasks.db` on macOS |
| Config | `$TASQX_CONFIG_DIR/config.toml`, else the platform config dir |
| Themes | `$TASQX_CONFIG_DIR/themes/*.toml` |
| Socket | `$TASQX_SOCK`, else a platform default (see [Daemon](The-Daemon.md#socket-addresses)) |

> **Note** Point `$TASQX_DB` at a scratch file to try anything in this guide
> without touching your real store. Every example below was run exactly that
> way.

The store is a SQLite file at `$TASQX_DB` if you set it, otherwise in your
platform's data directory. `tasqx config store` tells you exactly which file a
command would write to. Back it up any time with
[`tasqx export`](Import-and-Export.md).
