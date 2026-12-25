# Writing a connector

[`tasqx sync`](../wiki/Syncing-Between-Machines.md) can use any place that holds a file.
A connector is a small program that puts the file there and gets it back. You can write
one in any language. tasqx starts it, sends JSON to it, and reads JSON from it.

This page is for programmers.

## The protocol

tasqx starts your program once for each step. It writes one JSON request to stdin and
reads one JSON reply from stdout. Every request and reply has `"protocol": 1`.

The exit code says how it went:

| Exit code | Means |
|---|---|
| `0` | The reply is an answer |
| `2` | Another computer pushed first. Only for `push` |
| anything else | It failed. tasqx shows what you wrote to stderr |

That is for a sync in a terminal. When the daemon syncs, tasqx cannot tell whether your
text holds a secret, so it says only that your connector failed. The same goes for the
versions that you give.

There are four steps:

| Verb | Request | Reply |
|---|---|---|
| `describe` | `{}` | `{name, version, protocol, fields: [{key, label, secret, help, help_url?}]}` |
| `configure` | `{values: {key: string}}` | `{ok: true}` or `{ok: false, error}` |
| `pull` | `{out_dir}` | `{snapshots: [{version, path}]}` |
| `push` | `{in_path, expected_version: string \| null}` | `{version}` or `{conflict: true}` |

The types are in `crates/tasqx-core/src/remote.rs`.

### describe

Say who you are, and what you need to know from the user. tasqx sends:

```json
{"protocol": 1, "verb": "describe"}
```

`tasqx-remote-dir` answers:

```json
{
  "protocol": 1,
  "name": "dir",
  "version": "0.20.0",
  "fields": [
    {
      "key": "path",
      "label": "Folder",
      "secret": false,
      "help": "An absolute path to a folder every machine can reach: a network share, or a folder Dropbox, iCloud Drive or Syncthing keeps in sync. Dedicate the folder to tasqx: keep nothing else in it."
    }
  ]
}
```

Each field needs a `key` and a `label`. Two fields cannot have the same key. Use
`secret: true` for a password. tasqx then hides it while the user types, and does not
accept it on the command line.

### configure

Check the answers of the user, for example by connecting. Keep what you need in your
[own folder](#state-directory). tasqx does not keep these values.

```json
{"protocol": 1, "verb": "configure", "values": {"path": "/mnt/share/tasqx"}}
```

```json
{"protocol": 1, "ok": true}
```

If an answer is wrong, reply with `{"protocol": 1, "ok": false, "error": "…"}` and exit
code 0.

### pull

Write every file that the remote has into `out_dir`, and name them. The folder already
exists. A path outside it is refused.

```json
{"protocol": 1, "verb": "pull", "out_dir": "/tmp/tasqx-sync-x1/pull"}
```

```json
{
  "protocol": 1,
  "snapshots": [{"version": "3f9c2e…", "path": "3f9c2e….tqx"}]
}
```

Normally there is one file. If the remote is empty, reply with an empty list. If a
program such as Dropbox made a copy after a conflict, give both.

### push

Upload the file `in_path`, but only if the remote still has `expected_version`. `null`
means: only if the remote is empty.

```json
{"protocol": 1, "verb": "push", "in_path": "/tmp/tasqx-sync-x1/push/out.tqx", "expected_version": "3f9c2e…"}
```

```json
{"protocol": 1, "version": "8a71b0…"}
```

If the remote has another version, change nothing. Reply with
`{"protocol": 1, "conflict": true}` and exit code 2. tasqx then pulls, merges and tries
again.

Checking and writing must be one step, or two computers can overwrite each other. Use
`If-Match` on an object store, a version column in a database, or a lock file.

### The file is encrypted

You never need to read the file. Give back exactly the bytes you got.

## On PATH, named `tasqx-remote-<name>`

Name your program `tasqx-remote-<name>`, or `tasqx-remote-<name>.exe` on Windows. Put it
in a folder on your `PATH`. On macOS and Linux it must be executable. Then the user can
choose it:

```console
tasqx sync setup <name>
```

## State directory

`TASQX_REMOTE_STATE_DIR` names a folder for your program only. It exists before your
program starts. Each task file has its own folder, and on macOS and Linux only the user
can read it. For the task file `tasks.db` it is `tasks.db.sync.remotes/<name>`, next to
that file. If tasqx 0.19.0 or older set up the sync, it stays `remotes/<name>` until the
next `tasqx sync setup`, and your program finds there what it kept. Any setup, also the first
one of a task file, can find files in the folder: an earlier setup left them, or another task
file that had the same name. So save everything you need from the answers in
`configure`, and use nothing that was there before. Always read the variable, and do not
build the path yourself.

If you keep something outside this folder, for example a password, give it a name that
belongs to these settings. Otherwise the setup of a second task file replaces it.

Keep passwords in the keyring of the system, if you can. `tasqx-remote-r2` does this.

## Environment rules

Your program gets the same environment variables as tasqx, except the ones that start
with `TASQX_SYNC_`. Those hold secrets of the sync itself. The answer to a `secret` field
comes to you once, in `configure`.

## Timeouts

`pull` and `push` may take 10 minutes. The other steps may take 120 seconds. After that,
tasqx stops your program. Give your own network calls a shorter limit.

## Testing against the conformance suite

There is a test that checks whether your connector follows the protocol. It is written
in Rust. Add it to your crate:

```toml
[dev-dependencies]
tasqx-core = { git = "https://github.com/dimitritholen/tasqx", features = ["conformance"] }
```

In a test, make a `Setup` and call `run`. Both are in the module `remote::conformance`:

| Field | What it holds |
|---|---|
| `program` | The path of your program |
| `work_dir` | A folder that the test may fill |
| `good` | Answers that connect to an empty remote |
| `bad` | One or more sets of answers that `configure` must refuse |

`crates/tasqx-remote-dir/tests/conformance.rs` is a complete example. The test stops at
the first thing that is wrong, and names it.

## Two reference connectors

- **`crates/tasqx-remote-dir`** keeps the file in a folder. Start with this one.
- **`crates/tasqx-remote-r2`** keeps it in Cloudflare R2, with a password in the keyring.

Both are small, and do not need the rest of tasqx. You can copy one and change it.
