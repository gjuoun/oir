---

title: MCP
description: stdio/HTTP transports, mcp.json config, mcp__ tool naming, resources and prompts.
order: 8
section: capabilities
---

# MCP

oir ships a built-in MCP client: on startup it connects to the configured servers and merges their tools into this session's tool surface.

## Config

Server definitions come from two files, with the project config appended after the user config:

1. `<config dir>/mcp.json`
2. `<cwd>/.oir/mcp.json`

The files are JSON objects whose top-level key is `servers` (`mcpServers` is also accepted); server names may only use `[A-Za-z0-9-]`. Each server uses exactly one of two transports:

| transport       | Fields                   | Notes                                                                                 |
| --------------- | ------------------------ | ------------------------------------------------------------------------------------- |
| stdio           | `command`, `args`, `env` | Spawns a child process; stdin/stdout carry JSON-RPC.                                  |
| streamable HTTP | `url`, `headers`         | Sends requests straight to the URL; legacy HTTP+SSE (`type: "sse"`) is not supported. |

## Tools and resources

- MCP server tools are exposed as `mcp__<server>__<tool>`; calls pass the permission gate as remote tools.
- Resource tools: `list_mcp_resources` (`server` optional, defaults to listing all servers that declare the resources capability) and `read_mcp_resource` (`server` and `uri` required); both pass the gate as meta tools.
- MCP prompts currently have only an internal query interface, with no model-facing tool yet (partial).
- After connecting, the tool catalog snapshot is fixed at startup; servers that fail to connect print one warning line to stderr and are skipped. Unconnected servers contribute no tools, and an unknown `mcp__` name returns an error listing the available names.

## Related config

`mcp.json` is one of the 6 config files in [Configuration](/docs/configuration/); for tool dispatch and the gate see [Permissions](/docs/permissions/).
