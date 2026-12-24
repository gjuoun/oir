---

title: Built-in tools
description: How read, write, edit, bash and process behave, and how long output is spilled to disk.
order: 5
section: capabilities
---

# Built-in tools

The local tools the model can call directly are read / write / edit / bash / process; codemode, subagents and MCP tools are dispatched by the Turn loop, described in [codemode](/docs/codemode/), [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) respectively.

## Tool table

| Tool      | Behavior                                                                                                                |
| --------- | ----------------------------------------------------------------------------------------------------------------------- |
| `read`    | Reads text (supports offset/limit) or lists a directory.                                                                |
| `write`   | Creates or overwrites a file, creating parent directories automatically.                                                |
| `edit`    | Replaces text exactly, requiring a unique match by default (optional `replace_all`).                                    |
| `bash`    | Runs a shell inside cwd; returns synchronously, or with `background: true` returns a background job handle immediately. |
| `process` | Manages background jobs: `action` is `list` / `status` / `kill`.                                                        |

## Background jobs

- Background shell jobs are capped at 64; each job has its own process group, stdout/stderr merge into a bounded capture, and the job is reaped when it finishes.
- `bash` with `background: true` returns a `[job <id> pid <n>]` handle immediately without blocking; `process` `list` lists jobs, `status` reads the output tail (`tail_lines` defaults to 50), and `kill` terminates the whole process group.

## Long output

When a local tool's output exceeds 30,000 bytes, the full result is saved to a file under the data directory and a middle-truncated preview is returned with a hint pointing at the spilled file.

## Dispatch

The advertised tool surface is read / write / edit / bash / process / agent / codemode / list_mcp_resources / read_mcp_resource; agent, codemode and MCP tools are dispatched by the Turn loop, and calling the local tool execution entry directly returns a hint error. All tool calls pass through the permission gate before dispatch, see [Permissions](/docs/permissions/).
