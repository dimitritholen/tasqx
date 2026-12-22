# Sync between machines

Use the same tasks on two or more computers. Each computer has its own complete copy,
so you can work without a network. `tasqx sync` sends your changes to one shared place
and gets the changes of the others.

The shared place is a folder, or a storage bucket at Cloudflare R2.

## The no-account start: a shared folder

You need a folder that every computer can reach. A folder in Dropbox, iCloud Drive or
Syncthing works, and so does a network drive. Make a new folder for tasqx, and put
nothing else in it.

1. Check that you have the connector. It is a second small program, `tasqx-remote-dir`.
   Homebrew and Scoop install it.
   [Without them](Getting-Started.md#the-sync-connectors) you add it yourself.

2. Say which folder to use:

   ```console
   tasqx sync setup dir --set path="$HOME/Dropbox/tasqx-sync"
   ```

   tasqx asks for a passphrase, twice. Choose a long one, of several words. tasqx
   encrypts everything with it before it goes to the folder. **Keep it somewhere safe.**
   Without it nobody can read the copy in the folder.

3. Sync:

   ```console
   tasqx sync
   ```

4. Do the same on the other computer, with the same folder and the **same passphrase**.

From then on, run `tasqx sync` when you start and when you stop working.

If two computers write at the same moment, Dropbox or Syncthing can make a second copy
of the shared file. The next `tasqx sync` reads both copies and merges them. It removes
the extra copy when it sends a new version. If nothing changed, nothing is sent, and the
copy stays until a later sync sends something.

## Cloudflare R2, step by step

Use this if you have no shared folder. The connector is `tasqx-remote-r2`.

1. **Make a bucket** in the Cloudflare dashboard, under R2. tasqx does not make it for
   you.
2. **Make an API token** under R2, Manage API tokens. Give it **Object Read & Write**
   for this bucket only. Copy the Access Key ID and the Secret Access Key. You see the
   secret once.
3. **Copy your account ID** from the R2 overview page. It has 32 characters.
4. **Run the setup.** It asks for these values and for a passphrase:

   ```console
   tasqx sync setup r2
   ```

   You can leave the object key empty. It is then `tasqx/snapshot.tqx`.
5. **Run `tasqx sync`.** Then do steps 4 and 5 on each other computer, with the same
   passphrase.

## tasqx sync

| Command | What it does |
|---|---|
| `tasqx sync` | Gets the changes of the others, adds yours, and sends the result |
| `tasqx sync --status` | Shows the connector and the last sync. It sends nothing |
| `tasqx sync setup dir` | Chooses the shared place |

`sync` prints one line:

```text
synced   1 new task   pushed 491ee175
```

If a task got another number on this computer, `sync` names it below that line, with
the old number, the title and the new number:

```text
synced   1 new task   pushed 491ee175
note: renumbered: #7 is taken here, so task "Call the dentist" is now #12
```

It names ten tasks at most, and then says how many more there are. To read them again
later, run `tasqx sync --status`. It keeps the last time that this happened.
`tasqx sync --status --json` lists all of them, each with the title it has now.

If a sync changes a number and then fails, its error says so, and the status names the
tasks. If tasqx cannot write that down, for example because another program holds the
file `tasks.db.sync.json`, the error itself names every task and gives the reason. Note
the new numbers then: the status does not have them. If the computer stops in the short
moment between the change and the note of it, nothing names those tasks.

If another computer sends its changes at the same moment, tasqx starts again, three
times at most. After that it exits with 5. Run it again. You lose nothing.

On one computer, a sync, a setup and a disconnect (`d` in `config edit`) of one task
file run one at a time. One that finds another running waits up to 5 seconds. It can
wait 5 seconds more when another task file in the same folder syncs through the same
connector. Then it stops and changes nothing. The commands exit with 5. The screen of
`config edit` shows the error and stays open. Try again when the other is done.

This uses file locks. If your task file is on a network drive, the drive may not pass
the locks on to other computers. Then two computers can do this at the same moment.

Run `tasqx sync setup` again with exactly the same settings, and the last sync is kept.
With another folder or bucket, or another access key for the same bucket, it starts as
`never synced`. That changes no tasks. If a setup fails, the connection you had stays
as it was. If a setup is stopped halfway, the next sync, setup or `d` puts the old
connection back first. An R2 secret that the setup already saved in the password store
of your system is not put back: the new one stays there.

`sync` runs once and stops. tasqx does not sync by itself. To do it on a schedule, see
[below](#headless-machines-and-ci).

Agents cannot sync. There is no MCP tool for it.

## What merges, and what wins

- **You changed different things.** Both changes are kept.
- **You changed the same field,** for example the title of one task. The last change
  wins, field by field.
- **Notes, checks, tags and dependencies** of both sides are kept. If you removed one,
  it is removed everywhere.
- **Tracked time** of both sides is added up.
- **You finished the same repeating task on both.** You get one next task, not two.
- **A new task can get another number.** If both computers made a task 7, one of them
  gets a new number on the other computer. So task 7 here can be task 12 there.
  [`tasqx sync` names each one](#tasqx-sync). The tasks you made on this computer keep
  their numbers here. Look at the title before you use a number you wrote down
  elsewhere.

## `config edit`'s Sync section

You can also do all this on a screen. Run `tasqx config edit`. Below the settings is a
line about sync, with these keys:

| Key | What it does |
|---|---|
| `c` | Choose a connector and fill in its settings |
| `s` | Sync now |
| `d` | Stop syncing on this computer. It asks first |

If a sync gives tasks another number, the screen lists all of them, also if the sync
then fails. `j` and `k` scroll, and `esc` goes back to the settings.

`d` removes two files on this computer: the record of the connection and the
passphrase file, `tasks.db.sync.key`. **Write the passphrase down before you press
`d`.** You need it to sync this computer again, and nobody can read the shared copy
without it.

The shared copy and the other computers stay as they are. The connector keeps its own
settings on this computer, in the folder `remotes` next to your task file. The R2
secret stays in the password store of your system.

## Secrets

**The passphrase** is in a file next to your task file, `tasks.db.sync.key`. It is not
sent anywhere.

**The R2 secret** is in the password store of your system, not in a file.

You cannot give a secret with `--set`, because your shell keeps a history of commands.
Type it when tasqx asks, or put it in an environment variable.

## Headless machines and CI

Without a terminal, tasqx cannot ask. Give every value in the command, and the secrets
in the environment:

```console
export TASQX_SYNC_PASSPHRASE='several long words'
export TASQX_SYNC_SECRET_ACCESS_KEY='...'
export TASQX_R2_SECRET_ACCESS_KEY='...'
tasqx sync setup r2 --set account_id=... --set bucket=tasqx --set access_key_id=... --set object_key=
tasqx sync
```

| Variable | What it holds |
|---|---|
| `TASQX_SYNC_PASSPHRASE` | The passphrase, read by `sync setup` |
| `TASQX_SYNC_SECRET_ACCESS_KEY` | The R2 secret, read by `sync setup`. Without it setup stops |
| `TASQX_R2_SECRET_ACCESS_KEY` | The R2 secret, read by the connector at every sync. While it is set, the secret is not put in the password store. Keep it set for every later `tasqx sync` |
| `TASQX_R2_ENDPOINT` | Another R2 address, for example `https://<account_id>.eu.r2.cloudflarestorage.com` for a bucket in the EU |

**On a schedule.** On macOS and Linux, add a line with `crontab -e`. This one syncs
every 15 minutes:

```text
*/15 * * * * /usr/local/bin/tasqx sync >>~/tasqx-sync.log 2>&1
```

On Windows:

```console
schtasks /create /tn "tasqx sync" /sc minute /mo 15 /tr "tasqx sync"
```

## Limits

- A task file has one shared place at a time.
- You can sync while the [daemon](The-Daemon.md) runs.
- To write your own connector, see
  [Writing a connector](../guides/writing-a-connector.md).
