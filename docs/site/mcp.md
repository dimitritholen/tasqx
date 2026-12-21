# The MCP server

An AI tool uses this server to read and change your tasks. To connect one, see
[Connect your agent](../wiki/Connect-Your-Agent.md). This page is for people who build a
client, or want to know what an agent sees.

## Reading and writing

Without an option the server can only read. `--scope write` lets it write too.
`tasqx setup` connects your agent with write access.

<!-- generated: mcp-scope -->

```console
$ tasqx mcp serve
tasqx mcp: serving over stdio (scope=read)
```

```console
$ tasqx mcp serve --scope write
tasqx mcp: serving over stdio (scope=write)
```

The scope is not a password. Anyone who can start tasqx on your computer can choose it.

### Refusing a write

A read-only server does not list the tools that write. If an agent calls one anyway, it
gets an error:

```console
$ echo '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tasqx_add_task","arguments":{"title":"nope"}}}' | tasqx mcp serve 2>/dev/null
{"id":4,"jsonrpc":"2.0","result":{"content":[{"text":"error [bad_request]: tool `tasqx_add_task` requires write scope, but this MCP server is running read-only. This cannot be changed from a tool call: the operator must relaunch the server as `tasqx mcp serve --scope write`.","type":"text"}],"isError":true,"structuredContent":{"error":{"code":"bad_request","message":"tool `tasqx_add_task` requires write scope, but this MCP server is running read-only. This cannot be changed from a tool call: the operator must relaunch the server as `tasqx mcp serve --scope write`."}}}}
```

## Talking to it

The server reads JSON-RPC 2.0 from stdin, one message on each line. It answers on
stdout. Messages for a person go to stderr.

The answer to `initialize` has a field `instructions`: a text of a few paragraphs that
tells the agent how to work. This example leaves it out. `tasqx mcp instructions` prints
it.

<!-- generated: mcp-initialize -->

The result of a tool is in a text block:

```console
$ echo '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"tasqx_list_tasks","arguments":{"filter":"+api"}}}' | tasqx mcp serve 2>/dev/null
{"id":3,"jsonrpc":"2.0","result":{"content":[{"text":"{\"count\":1,\"next_offset\":null,\"store_empty\":false,\"tasks\":[{\"blocked\":false,\"priority\":\"H\",\"project\":\"work\",\"short_id\":1,\"status\":\"pending\",\"tags\":[\"api\"],\"title\":\"Write the API guide\",\"urgency\":6.0}],\"total\":1}","type":"text"}],"isError":false}}
```

## Rules for a client

- **Lists come in pages.** Send `limit` and `offset`. Go on with `next_offset` until it
  is `null`.
- **`null` means not sent,** for the arguments of a tool. Inside `set` it is different:
  `"set": {"due": null}` empties the due date. The clearer way to empty a field is
  `clear`: `"clear": ["due"]`. To take a document out of its project, send
  `"project": ""`.
- **Long answers are cut.** The answer then says how to read the rest.
- **`tasqx_get_task` answers with text to read.** Send `include_json: true` to get the
  JSON too, or `view: "card"` for a box to show to a person.
- **The schemas are not strict schemas.** A client that needs strict ones has to convert
  them. tasqx accepts the `null` values that such a client sends.

## Which tools are listed

| Option | What is listed |
|---|---|
| none | The six tools that only read |
| `--scope write` | All sixteen tools. `tasqx setup` registers the server this way |
| `--scope write --tools core` | Ten tools, for a client that sends the whole list each time. The others still work |
| `--scope write --legacy-tools` | Also thirty-five names of older releases, 51 in all. These names work without this option too |

## Every tool

Each tool has its own page. `readOnlyHint` and `destructiveHint` say what a tool can do,
so a client can ask the user before it calls one.

<!-- generated: mcp-index -->

## What an agent cannot reach

These methods have no tool. You can still call them with `tasqx api`.

<!-- generated: mcp-unexposed -->
