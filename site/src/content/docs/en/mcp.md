---

title: MCP
description: three transports (stdio, streamable HTTP and legacy HTTP+SSE), config.json mcp-key config, mcp__ tool naming and prompts.
order: 6
section: capabilities
---

# MCP

oir has a built-in MCP client. At session start it connects to the configured servers and adds their tools to the session's tool surface.

## Config

Server definitions come from the `mcp` key. User-layer and project-layer servers accumulate. `type` selects the transport: `stdio` (a local child process), `http` (streamable HTTP), or `sse` (legacy HTTP+SSE).

```json
{
  "mcp": {
    "servers": {
      "local": {
        "type": "stdio",
        "command": "npx",
        "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"],
        "env": { "LOG_LEVEL": "info", "API_KEY": "${MY_API_KEY}" }
      },
      "remote": {
        "type": "http",
        "url": "https://mcp.example.com/mcp",
        "headers": { "Authorization": "Bearer ${MCP_TOKEN}" }
      }
    }
  }
}
```

For the field rules of each transport, and how `env` and `headers` values resolve and fail, see the [Configuration guide](/docs/configuration/): string values resolve as a literal, a `"${NAME}"` interpolation, or a `!command`; object-form values were removed.

## Tools

- MCP server tools are exposed as `mcp__<server>__<tool>`. In a codemode script, call them as `tools.mcp__<server>__<tool>({ ... })`.
- Calls dispatch directly, with no permission gate.
- MCP prompts currently have only an internal query interface and no model-facing tool (partial).
- Timeouts, protocol version, and result truncation rules are in [How it works](/docs/architecture/).

## Related config

The `mcp` key lives in the `config.json` described in the [Configuration guide](/docs/configuration/). See [Config location and schema](/docs/config-location/) for config location and layers.
