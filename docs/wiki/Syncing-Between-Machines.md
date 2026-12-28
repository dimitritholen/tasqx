# Sync between machines

Use the same tasks on two or more computers. Each computer has its own copy of the
tasks, so you can work without a network. `tasqx sync` sends your changes to one shared place
and gets the changes of the others.

The shared place is a folder, or a storage bucket at Cloudflare R2.

## The no-account start: a shared folder

You need a folder that every computer can reach. OneDrive, Dropbox and iCloud Drive
work, and so do Syncthing and a network drive.

1. Check that you have the connector. It is a second small program, `tasqx-remote-dir`.
   Homebrew and Scoop install it.
   [Without them](Getting-Started.md#the-sync-connectors) you add it yourself.

2. Run the setup:

   ```console
   tasqx sync setup
   ```

   It lists the OneDrive, Dropbox and iCloud Drive folders on this computer. Press the
   number of one. tasqx makes its own folder in it, `tasqx-sync`, and shows you the path
   before it writes anything. Press `p` to type the path of another folder.

3. Write down the passphrase. tasqx proposes six random words. Press Enter to use them,
   or `o` to type your own, of several words. tasqx encrypts everything with it before it
   goes to the folder. **Keep it somewhere safe,** and not only on this computer. Without
   it nobody can read the copy in the folder. The six words are on a page of their own.
   They are gone when you leave it, also from the history of your terminal. If the window
   is too small to show the whole page, tasqx asks you to make it larger. If tasqx does not
   know that your terminal can forget a page, it shows no words, and you type your own.

4. Sync:

   ```console
   tasqx sync
   ```

5. Wait until the cloud app has brought that copy to the other computer. Then do the
   same there. The list marks the folder that has a tasqx copy. Press its number, and
   then Enter to join the copy. Type the **same passphrase**. tasqx tries it on the copy
   first. If it is wrong, tasqx asks again, and changes nothing. If the copy goes away
   while tasqx asks, tasqx stops and changes nothing.

From then on, run `tasqx sync` when you start and when you stop working, or let tasqx
[sync by itself](#sync-by-itself).

**Everything in the `tasqx-sync` folder belongs to tasqx.** Keep no files of your own in
it, and no copies of its files: tasqx can merge such a copy and then remove it.

**Use the same version of tasqx on all computers.** 0.18.0 and older do not know the
second copy that OneDrive makes [when two computers write at the same
moment](#when-two-computers-write-at-the-same-moment). They can delete the changes in it
from the folder, and changes that your cloud app is still bringing.

### When setup does not find or take your folder

- **Your folder is not in the list.** tasqx looks where the cloud apps say their folder
  is. It does not search your disk. A second business account, or a cloud app it does not
  know, is not in the list. Press `p` and type the path. If other files are in that
  folder, tasqx makes `tasqx-sync` in it. There is no iCloud Drive on Linux.
- **tasqx cannot write in it.** Setup says why and asks again.
- **There is a copy right in your cloud folder,** and not in `tasqx-sync`. An earlier setup
  by path can have put it there. Setup says so. Press Enter to use it.
- **The copy is not completely on this computer yet.** Some cloud apps keep a file online
  until you open it. Setup waits a minute at most, and then says what is missing. Press
  Esc to stop the wait. See that the cloud app runs and is signed in, let it finish, and
  try again. `tasqx sync` also stops then, and does not write over the copy.
- **The cloud app has finished, and the copy is still not complete.** Do not delete
  anything in the folder. It can hold tasks that no computer has.
  1. Look for the missing file in the deleted files of your cloud app, and put it back.
  2. If that does not help, run `tasqx sync` on the computer with the newest tasks.
  3. If that does not help either, run `tasqx sync setup` on every computer, and choose a
     new folder. Keep the old folder until all your tasks are on every computer.
- **A file named `history` is not a file of tasqx.** tasqx keeps a file of its own under that
  name, and does not write over yours. Move your file to another folder.
- **tasqx says that the folder holds the copies of computers that were set up apart.** Each
  has its own passphrase, and no passphrase opens them all. So every sync stops there, and
  changes nothing in the folder. tasqx names the files that your passphrase does not open.
  To bring all tasks together:
  1. Leave that folder as it is, and keep it until you see all your tasks on every computer.
  2. On one computer, run `tasqx sync setup`. Press `p`, type the path of a new folder in
     your cloud folder, and choose a passphrase. Then run `tasqx sync`.
  3. When your cloud app has finished, do the same on each other computer, with the same new
     folder and the same passphrase.
  4. Run `tasqx sync` once more on every computer.

  Every computer brings the tasks that are in its own task file.
- **`tasqx sync` says that a snapshot was refused.** This computer has another passphrase
  than the copy. Run `tasqx sync setup` again here, and type the passphrase of the
  computer that made the copy.
- **This computer already syncs with another place.** Setup shows where, and says that the
  new place takes over. The old copy stays where it is, and your tasks stay on this
  computer. Press Esc to keep the old place.

tasqx cannot see if you are signed in to the cloud app. If you are not, the folder stays
on this computer only.

### When two computers write at the same moment

If two computers write at the same moment, OneDrive, Dropbox, iCloud Drive or Syncthing
can make a second copy of the shared file. The next `tasqx sync` reads both copies and
merges them. It removes the extra copy when it sends a new version. If nothing changed,
nothing is sent, and the copy stays until a later sync sends something.

The changes of another computer can arrive before the file that points to them. tasqx
keeps them until it has seen them unused on seven later days, so the folder can hold more
than the last few versions.

## Sync by itself

tasqx can sync for you, so that you do not have to type `tasqx sync` again. This is off until
you turn it on. At the end of `sync setup` and `sync join`, press `y`. Or do it later, on
each computer:

```console
tasqx config set sync.automatic true
tasqx daemon
```

**It works only while `tasqx daemon` runs.** The daemon does not start by itself. No other
command starts it, and the desktop app does not either. Start it yourself and leave it
running, or let your computer
[start it when you sign in](The-Daemon.md#start-it-when-you-sign-in). You need no restart of
the daemon after you turn automatic sync on or off.

The daemon then syncs:

- **after a change,** once nothing has changed for 10 seconds. If the changes go on, it
  waits 2 minutes at most.
- **every 5 minutes,** to get the changes of your other computers. Each time it downloads
  the shared copy, also when nothing is new. On a connection where you pay for data, leave
  this off.
- **when the daemon starts.**

A change that comes from another computer is not sent back, so your computers do not keep
each other busy.

**You can still run `tasqx sync` at any moment.** It goes first: an automatic sync that is
busy stops for it and tries again later. If that one is already sending your changes, your
sync says so and waits until they are sent, 2 minutes at most.

**To see how it goes,** run `tasqx sync --status`. It shows if automatic sync is on, when it
last ran and what it did. If it failed, the status shows why, since when, and if you have to
do something. The [desktop app](Desktop-App.md#sync) shows the same in Settings. Other
commands say nothing about it and do not wait for it.

**When it fails,** for example without a network, it tries again after 5, 10 and 20 minutes,
and then every 30 minutes. Your changes stay on this computer until it works again. It asks
nothing and guesses nothing. It stops and waits for you when:

- the passphrase of this computer does not open the shared copy;
- the folder holds copies with different passphrases;
- a setting is wrong, or the connector is not there;
- your task file was replaced, or put back from an older copy;
- the settings lead to another folder or bucket than at the last sync. For R2 the address in
  `TASQX_R2_ENDPOINT` counts too. Run `tasqx sync` if this task file belongs there;
- sync was set up by tasqx 0.19.0 or older, and the setup of another task file in the same
  folder may have changed the settings. Those versions kept them for all task files in a
  folder together. Run `tasqx sync setup` and choose the same place again;
- sync was set up by tasqx 0.18.0 or older. Run `tasqx sync` once. If automatic sync still
  cannot go on after it, `tasqx sync` says why.

It then looks again when you run `tasqx sync` or `tasqx sync setup`, when the daemon starts,
and after 6 hours. If the shared copy is gone, it makes no new one. It keeps looking, and
`tasqx sync` puts the copy back.

**Secrets from a shell.** The daemon finds the R2 secret in the password store of your
system. If you gave it in `TASQX_R2_SECRET_ACCESS_KEY` instead, or if you use
`TASQX_R2_ENDPOINT`, the daemon has it only when you start the daemon from a shell where it
is set. tasqx says so when you turn automatic sync on.

**To turn it off:**

```console
tasqx config set sync.automatic false
```

An automatic sync that is running stops too, unless it is already sending your changes. A
sync that somebody asked for goes on. You can also change it on the screen of
`tasqx config edit`, or in the [desktop app](Desktop-App.md#sync). The setting is for every task
file on this computer that syncs. `sync setup` does not ask again when it is already on.

## Cloudflare R2, step by step

Use this if you have no shared folder. The connector is `tasqx-remote-r2`.

1. **Make a bucket** in the Cloudflare dashboard, under R2. tasqx does not make it for
   you.
2. **Make an API token** under R2, Manage API tokens. Give it **Object Read & Write**
   for this bucket only. Copy the Access Key ID and the Secret Access Key. You see the
   secret once.
3. **Copy your account ID** from the R2 overview page. It has 32 characters.
4. **Run the setup,** and press `r`:

   ```console
   tasqx sync setup
   ```

   It asks for these values. You can leave the object key empty. It is then
   `tasqx/snapshot.tqx`. Then write down the passphrase that it proposes. At the end it
   shows a [join code](#join-with-a-code).
5. **Run `tasqx sync`.**
6. **On each other computer,** run `tasqx sync join` and the code. Type the Secret Access
   Key and the passphrase. Then run `tasqx sync`.

### Join with a code

The join code saves you from typing the settings of R2 again. It looks like this:

```console
tasqx sync join TQX1-44ZH-P34Y-B9YM-G9NH-W3TC-5P59-DSBG-MX31-EDRQ-G8CX-5SXP-3H7R-M0TY-DMDQ-4169-Z2HY-03XD-QVPY
```

- **It holds no secret.** It has the account ID, the bucket, the Access Key ID and the
  object key. Nobody can read your tasks with it. You type the Secret Access Key and the
  passphrase yourself, so keep both. Cloudflare shows the secret only once.
- **You can send it in a chat or type it over.** Capitals, dashes and spaces do not
  matter. Put quotes around a code that is on more than one line. If you make a typing
  mistake, tasqx says so and changes nothing.
- **To see it again,** run `tasqx sync join` without a code on a computer that syncs. The
  code does not expire. It changes only when you change the settings.
- **Look at the bucket and the account ID** that tasqx shows before you press Enter. If
  they are not yours, press Esc. If `TASQX_R2_ENDPOINT` is set on this computer, tasqx
  shows that address too.
- **tasqx tries the secret and the passphrase first.** If one is wrong, nothing is saved.
  If the bucket is still empty, run `tasqx sync` on the first computer.
- **If this computer already syncs,** joining takes the place of that. tasqx shows where it
  syncs now before you press Enter. The old copy stays where it is, and your tasks stay.
- **`TASQX_R2_ENDPOINT` is not in the code.** If you set it on the first computer, for
  example for a bucket in the EU, set it on the other one too.

A folder has no join code. Run `tasqx sync setup` and choose the folder.

## tasqx sync

| Command | What it does |
|---|---|
| `tasqx sync` | Gets the changes of the others, adds yours, and sends the result |
| `tasqx sync --status` | Shows the connector, the last sync and [automatic sync](#sync-by-itself). It sends nothing |
| `tasqx sync setup` | Asks where the shared place is, and sets it up |
| `tasqx sync setup dir` | Sets up a folder. It asks for the path |
| `tasqx sync setup r2` | Sets up an R2 bucket |
| `tasqx sync join <join-code>` | Sets up the R2 bucket of another computer |
| `tasqx sync join` | Shows the join code of this computer |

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

It does the same for a quick note, which has a number of its own, with the first words
of the note:

```text
note: renumbered: note #3 is taken here, so note "Buy milk" is now note #5
```

If you finished the same repeating task on two computers, both made the next one, and
`sync` makes one task of them. If a number is gone after that, it says which task to
look at instead:

```text
note: occurrence #9 duplicated #7 (both spawned from #3); kept #7
```

A number that changes more than once in one sync is named once, with the number that
opens the task at the end. If nothing has the old number any more, the line says that it
"was taken here".

It prints ten of these lines at most, and then says how many more there are. To read
them again later, run `tasqx sync --status`. It keeps the last time that this happened.
`tasqx sync --status --json` lists all of them, with the title or first words they
have now.

If a sync changes a number and then fails, its error says so, and the status names the
numbers. The next sync adds its own to them and prints only those, so read the status
for all of them. If tasqx cannot write that down, for example because another program holds the
file `tasks.db.sync.json`, the error gives the reason and names every number that the
status does not have. Note those numbers then. If the computer stops in the short
moment between the change and the note of it, nothing names those tasks.

If another computer sends its changes at the same moment, tasqx starts again, three
times at most. After that it exits with 5. Run it again. You lose nothing.

On one computer, a sync, a setup and a disconnect (`d` in `config edit`) of one task
file run one at a time. One that finds another running waits up to 5 seconds.
Then it stops and changes nothing. The commands exit with 5. The screen of
`config edit` shows the error and stays open. Try again when the other is done.

This uses file locks. If your task file is on a network drive, the drive may not pass
the locks on to other computers. Then two computers can do this at the same moment.

Run `tasqx sync setup` again with exactly the same settings, and the last sync is kept.
With another folder or bucket, or another access key for the same bucket, it starts as
`never synced`. That changes no tasks. If a setup fails, the connection you had stays
as it was. If a setup is stopped halfway, the next sync, setup or `d` puts the old
connection back first. An R2 secret that the setup already saved in the password store
of your system is not put back: the new one stays there.

`sync` runs once and stops. To let tasqx do it for you, see
[Sync by itself](#sync-by-itself).

Agents cannot sync. There is no MCP tool for it.

### Several task files in one folder

Each task file has its own sync: its own shared place, settings and passphrase. What
you do with one changes nothing for the others.

tasqx 0.19.0 and older kept the settings of a connector once for all task files in a
folder, in `remotes`. A task file that was set up then goes on with them, and you do not
have to set it up again. Only when tasqx cannot tell whether they are from this task
file, `tasqx sync` stops, sends nothing and exits with 2. That can happen when a second
task file in the folder was set up through the same connector. Run `tasqx sync setup`
for the one that stopped, and choose its place again.

After a setup, that task file no longer syncs with tasqx 0.19.0 or older. The older one
says that `tasks.db.sync.json` "is not a valid sync state", and sends nothing. To go back
to it for good, remove that file and run `tasqx sync setup` with the older one.

### Rename or move a task file

1. **Close everything that uses the task file:** the desktop app, `tasqx daemon`, and AI
   tools, which run `tasqx mcp serve`. Windows does not move a file that is open. macOS and
   Linux do, and then your last changes can stay behind.

2. **Run `tasqx sync`.** If a setup was stopped halfway, this puts back what was there
   before it. The file `tasks.db.sync.setup` is then gone. Is there still a file
   `tasks.db-wal`? Then something has the task file open. Close it, and run `tasqx sync`
   again.

3. **Look for the folder `tasks.db.sync.remotes`.** If sync is set up and the folder is not
   there, tasqx 0.19.0 or older set it up. Run `tasqx sync setup` and choose the same place
   again, now or after the move.

4. **Look for a `.sync.remotes` folder with the new name.** A task file that had this name
   before leaves it, also when you disconnected it. Remove it, or give it another name. If
   you do not, `mv` and `Move-Item` put your folder inside the old one, and say nothing.

5. **Move all of these, or give all of them the new name.** Keep what comes after
   `tasks.db`:

   - `tasks.db`: your tasks;
   - `tasks.db.sync.json`: where it syncs, and the last sync;
   - `tasks.db.sync.key`: the passphrase;
   - `tasks.db.sync.remotes`: the folder with the settings of the connector.

6. **Give the new path** to all that you closed. Set `TASQX_DB` to it too, also if you did
   not set it before. Without that, tasqx can make a new, empty task file at the default place
   and work on that one. Then run `tasqx sync`.

If the folder is not there after the move, or if it is from another task file, `tasqx sync`
stops, sends nothing and exits with 2. Put the right folder there, or run `tasqx sync setup`
and choose the same place again.

## What merges, and what wins

- **You changed different things.** Both changes are kept.
- **You changed the same field,** for example the title of one task. The last change
  wins, field by field.
- **Notes, checks, tags and dependencies** of both sides are kept. If you removed one,
  it is removed everywhere. A note that you took back with `tasqx undo` goes everywhere
  too, unless you had edited it on the other computer.
- **Tracked time** of both sides is added up. If you took back a change of it with
  `tasqx undo`, that change no longer counts on any computer.
  For these two, install the new version on every computer first. One with an older
  version keeps the note, and it can make the tracked time wrong again. That time then
  stays wrong until you correct it with `tasqx adjust`.
- **Token counts** of both sides are kept. If you corrected or removed one, the old one
  is gone everywhere. If you corrected the same one on both, the last correction stays.
- **You archived a project,** or brought one back. The last change wins. Tasks that you
  added to it on the other computer meanwhile come over, and it stays archived.
- **You finished the same repeating task on both.** You get one next task, not two. On
  one of the computers its number can then be gone.
  [`tasqx sync` says which task has it now](#tasqx-sync).
- **You took back `done` on a repeating task** with `tasqx undo`. The next task goes on
  the other computer too, unless you have already done something with it there, or
  edited the repeating task since.
- **A new task can get another number.** If both computers made a task 7, one of them
  gets a new number on the other computer. So task 7 here can be task 12 there.
  [`tasqx sync` names each one](#tasqx-sync). The tasks you made on this computer keep
  their numbers here. Look at the title before you use a number you wrote down
  elsewhere. The same goes for quick notes.

## `config edit`'s Sync section

You can also do this on a screen, but it does not look for your cloud folders and
proposes no passphrase. Run `tasqx config edit`. Below the settings is a
line about sync, with these keys:

| Key | What it does |
|---|---|
| `c` | Choose a connector and fill in its settings |
| `s` | Sync now |
| `d` | Stop syncing on this computer. It asks first |

If a sync changes numbers, the screen lists all of them, also if the sync
then fails. `j` and `k` scroll, and `esc` goes back to the settings.

`d` removes two files on this computer: the record of the connection and the
passphrase file, `tasks.db.sync.key`. **Write the passphrase down before you press
`d`.** You need it to sync this computer again, and nobody can read the shared copy
without it.

The shared copy and the other computers stay as they are. The connector keeps its own
settings on this computer, in the folder `tasks.db.sync.remotes` next to your task file,
or in `remotes` when tasqx 0.19.0 or older set it up. The R2
secret stays in the password store of your system.

## Secrets

**The passphrase** is in a file next to your task file, `tasks.db.sync.key`. It is not
sent anywhere.

**The R2 secret** is in the password store of your system, not in a file.

You cannot give a secret with `--set`, because your shell keeps a history of commands.
Type it when tasqx asks, or put it in an environment variable.

## Headless machines and CI

Without a terminal, tasqx cannot ask, and it proposes no folder and no passphrase. Name
the connector, give every value in the command, and the secrets in the environment. For
a folder:

```console
export TASQX_SYNC_PASSPHRASE='several long words'
tasqx sync setup dir --set path="$HOME/Dropbox/tasqx-sync"
```

For R2:

```console
export TASQX_SYNC_PASSPHRASE='several long words'
export TASQX_SYNC_SECRET_ACCESS_KEY='...'
export TASQX_R2_SECRET_ACCESS_KEY='...'
tasqx sync setup r2 --set account_id=... --set bucket=tasqx --set access_key_id=... --set object_key=
tasqx sync
```

When the folder or bucket holds a copy already, `sync setup` and `sync join` try the
passphrase on it. If it is wrong they change nothing and exit with 2. On a new computer your
cloud app may still be downloading the copy. `sync setup` then waits up to a minute for it,
changes nothing and exits with 2. Run the same command again once the copy is there.

With a [join code](#join-with-a-code) you need no `--set`. The two `SECRET_ACCESS_KEY`
variables and the passphrase stay as above:

```console
tasqx sync join TQX1-...
```

| Variable | What it holds |
|---|---|
| `TASQX_SYNC_PASSPHRASE` | The passphrase, read by `sync setup` and `sync join` |
| `TASQX_SYNC_SECRET_ACCESS_KEY` | The R2 secret, read by `sync setup` and `sync join`. Without it they stop |
| `TASQX_R2_SECRET_ACCESS_KEY` | The R2 secret, read by the connector at every sync. While it is set, the secret is not put in the password store. Keep it set for every later `tasqx sync` |
| `TASQX_R2_ENDPOINT` | Another R2 address, for example `https://<account_id>.eu.r2.cloudflarestorage.com` for a bucket in the EU |

**On a schedule.** A computer without a daemon can sync on a schedule. A script gets no
question about [automatic sync](#sync-by-itself). On macOS and Linux, add a line with
`crontab -e`. This one syncs every 15 minutes:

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
