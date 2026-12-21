# The JSON API

Everything tasqx does goes through one API. The command line is a client of it, and
so is the MCP server. You send one JSON request and get one JSON response.

## The transport

`tasqx api` reads one request on stdin and writes one response on stdout. There is
no framing and no handshake, and it needs no daemon.

```console
echo '{"tasqx":"1","method":"task.list"}' | tasqx api
```

For many calls on one connection, talk to the [daemon](../wiki/The-Daemon.md) socket
instead. It takes the same requests, one per line.

## Request

```json
{
  "tasqx":  "1",            // API major. Required.
  "id":     "e1",           // Optional. Echoed back if present.
  "method": "task.list",    // Required.
  "params": { }             // Optional; defaults to {}.
}
```

## Response

Success carries `result`; failure carries `error`. `ok` tells you which without
looking further.

<!-- generated: api-response -->

## Errors

An error is a value, not a crash. It carries a stable `code`, a `message` for a
person, and `data` for a program. The exit codes of the command line are these same
codes.

| Code | Exit | Means |
|---|---|---|
| `bad_request` | 2 | Malformed params, an unparseable date, contradictory input. |
| `not_found` | 4 | No such task, project or reference. |
| `conflict` | 5 | A lost `expected_rev` race, or a lifecycle rule. |
| `unsupported_version` | 6 | The `tasqx` major you sent is not this build's. |
| `internal` | 1 | A bug or an I/O failure. Should not happen. |

```console
$ echo '{"tasqx":"1","id":"e2","method":"task.get","params":{"ref":"999"}}' | tasqx api
{"error":{"code":"not_found","data":{"short_id":999},"message":"no task with short_id 999"},"id":"e2","ok":false,"tasqx":"1"}
```

A version mismatch is caught before anything runs, and `data` names the major that
is supported.

```console
$ echo '{"tasqx":"2","id":"v1","method":"task.list"}' | tasqx api
{"error":{"code":"unsupported_version","data":{"supported":"1"},"message":"unsupported api major version: 2"},"id":"v1","ok":false,"tasqx":"1"}
```

## Feature detection

Do not guess what a build supports. `core.capabilities` lists it, and also reports
the current default project.

<!-- generated: api-capabilities -->

## Reading tasks without the API

Any command with `--json` prints the raw API result: the same bytes the response's
`result` would carry. That is usually the shortest way from a shell script to
structured data.

<!-- generated: api-show-json -->

## How the pieces fit

The core is a plain Rust library. The command line links it and calls functions
in the same process. The JSON API is a thin envelope over that same dispatch layer,
so calling a function and sending a JSON command run identical code.

<!-- generated: architecture -->

## Every change is logged

Adding, modifying, completing: each writes its row to an append-only `events` table
inside the same SQLite transaction as the change itself. The log cannot drift from
the data. That is what makes [charts](../wiki/Reports-and-Charts.md#tasqx-chart),
[reminders that fire once](../wiki/Dates-Reminders-and-Recurrence.md#it-fires-exactly-once)
and [sync](../wiki/Syncing-Between-Machines.md) possible.

## Every method

Grouped by the object they act on. Each has its own page, with its parameters, what
it answers, and a real request and response.

<!-- generated: api-index -->
