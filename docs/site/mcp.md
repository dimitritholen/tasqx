# The MCP server

tasqx has an MCP server built in, so an AI agent reads and changes your tasks with no
glue code. To connect a client, see
[Connect your agent](../wiki/Connect-Your-Agent.md).

## It fails closed

The default is read-only. Write access is an explicit choice for this one local
process. Scope is configuration, not a credential.

<!-- generated: mcp-scope -->

```console
$ tasqx mcp serve
tasqx mcp: serving over stdio (scope=read)
```

```console
$ tasqx mcp serve --scope write
tasqx mcp: serving over stdio (scope=write)
```

## Refusing a write

Ask a read-only server to write, and it refuses by name:

```console
$ echo '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tasqx_add_task","arguments":{"title":"nope"}}}' | tasqx mcp serve 2>/dev/null
{"id":4,"jsonrpc":"2.0","result":{"content":[{"text":"error [bad_request]: tool `tasqx_add_task` requires write scope, but this MCP server is running read-only. This cannot be changed from a tool call: the operator must relaunch the server as `tasqx mcp serve --scope write`.","type":"text"}],"isError":true}}
```

## Talking to it

Newline-delimited JSON-RPC 2.0 on stdin and stdout. Diagnostics go to stderr only,
so stdout carries nothing but responses.

The `initialize` result carries `instructions`: a workflow the host may put in the
agent's system prompt, so the agent is told when to reach for tasqx and not only what
it can call. It is a few paragraphs long, so it is left out of this example.

<!-- generated: mcp-initialize -->

A tool call answers with a text block that holds the result:

```console
$ echo '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tasqx_list_tasks","arguments":{"filter":"+api"}}}' | tasqx mcp serve 2>/dev/null
{"id":3,"jsonrpc":"2.0","result":{"content":[{"text":"{\n  \"count\": 1,\n  \"next_offset\": null,\n  \"store_empty\": false,\n  \"tasks\": [\n    {\n      \"blocked\": false,\n      \"due\": \"2026-07-17T00:00:00Z\",\n      \"priority\": \"H\",\n      \"project\": \"work.tasqx\",\n      \"short_id\": 1,\n      \"status\": \"pending\",\n      \"tags\": [\n        \"api\",\n        \"release\"\n      ],\n      \"title\": \"Ship the v1 JSON API freeze\",\n      \"urgency\": 17.5\n    }\n  ],\n  \"total\": 1\n}","type":"text"}],"isError":false}}
```

## Wiring it into a client

Most MCP clients take a command and arguments. Pass the scope you want:

```json
{
  "mcpServers": {
    "tasqx": {
      "command": "tasqx",
      "args": ["mcp", "serve", "--scope", "write"]
    }
  }
}
```

> **Note** Start an agent with the default read scope. Give it write once you have
> watched what it does with read.

## Listing fewer tools, or the old ones

Tools are grouped by object and effect: a read tool never writes, and every permanent
delete is `tasqx_remove`. `tasqx mcp serve --tools core` lists only the tools a work
session uses, for a client that pays for every listed byte; the rest still answer.

`tasqx mcp serve --legacy-tools` also lists the one-verb tools of earlier releases,
each naming the tool and action that replaces it. Those old names answer either way;
the changelog lists the few answers that changed. With `--tools core` as well, the old
names are listed too, outside the core listing's budget.

## Every tool

Each has its own page, with its arguments and a call. The annotations `readOnlyHint`
and `destructiveHint` let a client judge a tool before it calls it.

<!-- generated: mcp-index -->

## What an agent cannot reach

These methods have no tool, each for a reason. A person can still run them with
`tasqx api`.

<!-- generated: mcp-unexposed -->
