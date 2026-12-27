---

title: MCP
description: streamable HTTP transport, config.json mcp-key config, mcp__ tool naming and prompts.
order: 5
section: capabilities
---

# MCP

oir ships a built-in MCP client: at session startup it connects to the configured servers and merges their tools into this session's tool surface.

## Config

Server definitions come from the `mcp` key in config, accumulated across layers (user layer first, then project; see [Config location and schema](/docs/config-location/) for where the layers live).

The value is a JSON object whose top-level key is `servers` (`mcpServers` is also accepted; `servers` wins when both exist); server names may only use `[A-Za-z0-9-]`. Only streamable HTTP is supported:

- A definition with `command` or with `type` / `transport` set to `stdio` is a config error (the stdio transport was removed in OIR-90); legacy HTTP+SSE (`type` or `transport` set to `sse`) is unsupported too.
- `url` is required and must be http(s); plain `http://` is allowed only for loopback hosts (`localhost`, `127.x.x.x`, `::1`), while remote servers must use https.
- The `env` key is unsupported. `headers` is a string-to-value object whose values may be literal strings or `{"env":"VAR"}` (resolved at config load from the request environment; a missing variable errors); other values such as `{"keychain":...}` error out.

## Tools

- MCP server tools are exposed as `mcp__<server>__<tool>`; calls dispatch directly (no permission gate) and do not go through the built-in `before_tool` / `after_tool` hooks.
- The handshake sends protocolVersion `2025-11-25` and accepts a server version of `2025-11-25` / `2025-06-18` / `2025-03-26` or an empty/missing field (anything else errors); after initialize it sends `notifications/initialized` and lists tools according to server capabilities. Initialize, list, and overall connect-handshake timeouts are all 10 s; tool calls are 120 s. HTTP transport requires the default Cargo `tls` feature (without it, all MCP connections error, including loopback `http://`).
- JSON-RPC errors come back as `JSON-RPC error <code>: <message>`; tool results render text blocks (or structuredContent JSON), and `isError` maps to the tool error flag; oversized MCP tool results undergo `FILE_POLICY` spilling (50,000 bytes, head 12 KiB / tail 4 KiB; see [Tools](/docs/tools/)).
- MCP prompts currently have only an internal query interface, with no model-facing tool yet (partial).
- Multiple servers connect in parallel while keeping config order; the daemon caches `Supervisor` by `(cwd, mcp_servers)` (capped at 64), reusing the tool catalog snapshot across sessions for the cache entry's lifetime. Connection failures emit a warning inside the daemon process (whose `stderr` is redirected to `Stdio::null()`, so warnings do not appear on the client terminal), and failed servers are not retried while cached; an unknown `mcp__` name returns an error listing the available names.

## Related config

The `mcp` key lives in the `config.json` described in the [Configuration guide](/docs/configuration/); see [Config location and schema](/docs/config-location/) for config location and layers.
