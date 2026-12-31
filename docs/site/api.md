# The JSON API

Use tasqx from your own script or program. You send one JSON request and get one JSON
answer. The command line and the MCP server use the same API.

## The transport

`tasqx api` reads one request from stdin and writes one answer to stdout. It needs no
daemon.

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

`ok` says whether it worked. If it did, there is a `result`. If not, there is an
`error`.

An answer can also have a `step`: the number of the step that the call wrote. A step is
what one call changed, and `tasqx undo --list` shows them. Not every change is one: an
import has no step. `event.revert` takes the number, and has its own rules for which
steps it can undo.

<!-- generated: api-response -->

## Errors

An error has a `code` that does not change between releases, a `message` for a person,
and `data` for a program. The exit code of `tasqx api` belongs to the `code`.

| Code | Exit | Means |
|---|---|---|
| `bad_request` | 2 | The request is wrong, for example a date it cannot read. |
| `not_found` | 4 | There is no such task, project or document. |
| `conflict` | 5 | The task changed since you read it, or its status does not allow this. |
| `unsupported_version` | 6 | You asked for an API version that this tasqx does not have. |
| `internal` | 1 | Something failed inside tasqx, or with the disk. |

```console
$ echo '{"tasqx":"1","id":"e2","method":"task.get","params":{"ref":"999"}}' | tasqx api
{"error":{"code":"not_found","data":{"short_id":999},"message":"no task with short_id 999"},"id":"e2","ok":false,"tasqx":"1"}
```

If you ask for another API version, nothing is done. `data` names the version you can
use.

```console
$ echo '{"tasqx":"2","id":"v1","method":"task.list"}' | tasqx api
{"error":{"code":"unsupported_version","data":{"supported":"1"},"message":"unsupported api major version: 2"},"id":"v1","ok":false,"tasqx":"1"}
```

## Feature detection

`core.capabilities` lists what this tasqx can do. It also names the default project.

<!-- generated: api-capabilities -->

## Reading tasks without the API

Any command with `--json` prints the same `result` as the API. In a shell script that is
often easier.

<!-- generated: api-show-json -->

## How the pieces fit

The core is a Rust library. The command line, the JSON API, the MCP server, the daemon
and the desktop app all use it, so they all follow the same rules.

<!-- generated: architecture -->

## Every change is logged

Each change is also written to a log, the `events` table, in the same step. The log is
what makes [charts](../wiki/Reports-and-Charts.md#tasqx-chart),
[reminders that fire once](../wiki/Dates-Reminders-and-Recurrence.md#it-fires-exactly-once)
and [sync](../wiki/Syncing-Between-Machines.md) possible.

## Every method

Each method has its own page, with its parameters, its answer and an example.

<!-- generated: api-index -->
