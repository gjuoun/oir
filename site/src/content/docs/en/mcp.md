---

title: MCP
description: three transports (stdio, streamable HTTP and legacy HTTP+SSE), config.json mcp-key config, mcp__ tool naming and prompts.
order: 6
section: capabilities
---

# MCP

oir ships a built-in MCP client: at session startup it connects to the configured servers and merges their tools into this session's tool surface.

## Config

Server definitions come from the `mcp` key in config, accumulated across layers (user layer first, then project; see [Config location and schema](/docs/config-location/) for where the layers live).

The value is a JSON object whose top-level key is `servers` (`mcpServers` is also accepted; `servers` wins when both exist); server names may only use `[A-Za-z0-9-]`. Three transports are supported, selected by the `type` field (the alias `transport` is also accepted):

- `stdio`: a local child process. `command` is required; `args` is an optional string array (default empty); `env` is an optional environment-variable object whose values work like headers (literal strings or `{"env":"VAR"}`, resolved at config load from the request environment, with a missing variable erroring; names must be non-empty and contain no `=` or NUL). Omitting `type` while giving `command` infers stdio. The child speaks newline-delimited JSON-RPC over stdin/stdout; its `stderr` is used only for error messages, and the child is killed when the server handle is dropped.
- `http`: streamable HTTP (the spellings `streamable-http` and `streamableHttp` are also accepted; this is the default when `type` is omitted). `url` is required; `headers` as below.
- `sse`: legacy HTTP+SSE. A GET with `Accept: text/event-stream` opens the event stream; the `endpoint` event provides the POST address (relative paths resolve against the original `url`), after which JSON-RPC is POSTed there and responses come back over the stream matched by id. `url` and `headers` follow the same rules as `http`.

```json
{
  "mcp": {
    "servers": {
      "local": {
        "type": "stdio",
        "command": "npx",
        "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
        "env": { "LOG_LEVEL": "info", "API_KEY": { "env": "MY_API_KEY" } }
      },
      "remote": {
        "type": "http",
        "url": "https://mcp.example.com/mcp",
        "headers": { "Authorization": { "env": "MCP_TOKEN" } }
      },
      "legacy": {
        "type": "sse",
        "url": "https://mcp.example.com/sse"
      }
    }
  }
}
```

Shared rules:

- `url` must be http(s); plain `http://` is allowed only for loopback hosts (`localhost`, `127.x.x.x`, `::1`), while remote servers must use https.
- One server may not give both `url` and `command`; an unknown `type`, a stdio server without `command`, an http/sse server without `url`, and malformed `args`/`env` values are all config errors. `headers` applies only to http/sse; `args`/`env` only to stdio.
- `headers` is a string-to-value object whose values may be literal strings or `{"env":"VAR"}` (resolved at config load from the request environment; a missing variable errors); other values such as `{"keychain":...}` error out.

## Tools

- MCP server tools are exposed as `mcp__<server>__<tool>`; calls dispatch directly (no permission gate) and do not go through built-in tool dispatch.
- The handshake sends protocolVersion `2025-11-25` and accepts a server version of `2025-11-25` / `2025-06-18` / `2025-03-26` or an empty/missing field (anything else errors); after initialize it sends `notifications/initialized` and lists tools according to server capabilities. Initialize, list, and overall connect-handshake timeouts are all 10 s; tool calls are 120 s (identical across transports). The http/sse transports require the default Cargo `tls` feature (without it, http/sse connections error); stdio does not depend on `tls` and works in lite builds.
- JSON-RPC errors come back as `JSON-RPC error <code>: <message>`; tool results render text blocks (or structuredContent JSON), and `isError` maps to the tool error flag; oversized MCP tool results spill at 50,000 bytes (12 KiB head / 4 KiB tail; see [Built-in tools](/docs/tools/)).
- MCP prompts currently have only an internal query interface, with no model-facing tool yet (partial).
- Multiple servers connect in parallel while keeping config order; the daemon caches `Supervisor` by `(cwd, mcp_servers)` (capped at 64), reusing the tool catalog snapshot across sessions for the cache entry's lifetime — evicting an entry kills any live stdio children with it. Connection failures emit a warning inside the daemon process (whose `stderr` is redirected to `Stdio::null()`, so warnings do not appear on the client terminal), and failed servers are not retried while cached; an unknown `mcp__` name returns an error listing the available names.

## Related config

The `mcp` key lives in the `config.json` described in the [Configuration guide](/docs/configuration/); see [Config location and schema](/docs/config-location/) for config location and layers.
