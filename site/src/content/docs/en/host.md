---

title: Host mode
description: Run an external coding harness as the main Agent inside the oir process and UI over ACP, with oir delegation tools exposed via MCP.
order: 7
section: capabilities
---

# Host mode

Host mode inverts control: an external coding harness (connected over ACP stdio) acts as the main Agent while running inside the `oir` process and UI, with `oir` acting as the ACP client and host. The harness keeps its own native tools (file read/write, shell, etc. — whether approvals are skipped is decided by the template's `command` arguments in that harness's own way), while `oir` exposes its subagent and peer delegation tools over MCP.

## Usage and templates

Enable Host mode with `--host <TEMPLATE>`. It **must be used with `-p` / `--print`**, otherwise oir exits 2 with an argument error; omitting the template name or passing an empty string also exits 2.

`TEMPLATE` names a `type: acp` peer template in the global config dir's `peers/` directory (default `~/.config/oir/peers/<template>.md`; the project layer `<cwd>/.oir/peers/*.md` still allows `type: oir` only). A missing template errors with ``host template `<name>` not found``; a non-`acp` template errors with ``host template `<name>` must be type acp``. The host session's `model`, `effort`, and `mode` come from the template (same as peers), not from CLI `-m` / `--effort`.

Example template (`~/.config/oir/peers/harness.md`; replace `command` with your ACP harness's launch command):

```markdown
---

type: acp
command: ["your-acp-harness", "acp"]
description: external ACP harness (host)
---
```

See [Peer templates](/docs/peer-templates/) for fields and strict frontmatter parsing; the same `type: acp` template can also be invoked as a background colleague via [Peers](/docs/peers/).

Starting and resuming a Host session:

```bash
# Start a new Host session (print mode; -p is required)
oir -p --host harness "Inspect the build scripts and suggest improvements"

# Continue the most recent Host session for this directory (same template required)
oir -p --host harness --continue "Apply the change you suggested"

# Resume a named Host session (or create it with that id)
oir -p --host harness --session my-host "Add unit tests"
```

## First-run flow

On a fresh Host session, `oir` drives the external harness in this order:

1. Spawn the harness subprocess (template `command` in the session `cwd`, inheriting the daemon environment with template `env` layered on top).
2. Run the ACP `initialize` handshake.
3. Call `session/new`, registering the `oir` MCP shim:
   `mcpServers: [{ name: "oir", command: <oir executable>, args: ["mcp-serve"], env: { OIR_DAEMON_SOCKET, OIR_HOST_TOKEN, OIR_HOST_SESSION } }]`.
   Exception: kiro (v3) drops stdio `mcpServers` entries passed over ACP (its `mcpCapabilities` are only http/sse), so the same shim entry is instead merged into the workspace config `<cwd>/.kiro/settings/mcp.json` under `mcpServers.oir` before the session starts, and `session/new` (and `session/load` on resume) passes `mcpServers: []`; the original file bytes are restored when the run ends (a file oir created is removed). Within one daemon only one kiro host run may be active per cwd (a second one errors; separate daemons are not mutexed). An existing `mcp.json` that is not valid JSON or whose `mcpServers` is not an object is refused; new directories are 0700 and the file is written as 0600 via an atomic sibling temp file + rename; `.kiro` / `.kiro/settings` / `mcp.json` symlinks and non-regular or >1 MiB `mcp.json` files are rejected. If the template `command` carries `--workspace-trust untrusted`, kiro will not load the workspace config and `oir` errors explicitly instead of silently running tool-less.
4. Apply `model`, `effort`, and `mode` via the config options exposed by the harness.
5. Send the first prompt as `host system prompt` + blank line + user prompt; subsequent rounds send only the task text (no role prompt is sent; Host mode uses the host system prompt).

## Host system prompt and `<oir-mcp>`

Because ACP has no dedicated system prompt field, `oir` prepends the host system prompt to the first prompt of a fresh session only, matching the root assembly order:

1. Host base preamble (runs in the workspace, uses the host harness's native tools)
2. Host `<rules>` (parallel tool calls in the same turn, verify narrowly and gate once, delegation is always async with no polling, concise replies, show every file path read or changed)
3. `<oir-mcp>`
4. `append_system_prompt` (when configured and non-empty)
5. `<project_context>`
6. `<cwd>`

Host mode **never renders `<codemode>`**: there is no `codemode` tool and no `tools.<name>()` proxy.

`<oir-mcp>` documents the six MCP delegation tools, injects the available `presets` and `peers` lists, and chooses the calling form from the template `command` program name (defaulting to `call_mcp_tool`):

| Harness form | Call syntax                                                                   |
| ------------ | ----------------------------------------------------------------------------- |
| Default form | `call_mcp_tool { ServerName: "oir", ToolName: "<tool>", Arguments: { ... } }` |
| Claude Code  | `mcp__oir__<tool>` (arguments object passed directly as the tool input)       |
| kiro         | `tool::oir::<tool>` (deferred: load the schema first with the built-in `load_resource` using `id` set to `tool::oir::<tool>`, then call with the arguments object) |

## MCP shim and the six delegation tools

`oir mcp-serve` is a hidden stdio MCP server subcommand spawned by the harness (not intended to be run directly by users). It handles:

- `initialize`: returns the protocol version, `tools` capability, and `serverInfo` (`oir`).
- `server/discover` / `ping`: returns `{}` (supports non-standard discovery probes from some harnesses).
- `tools/list`: forwards a `HostTools` request over the daemon socket and returns the six tool definitions.
- `tools/call`: forwards a `HostToolCall` request over the daemon socket, authenticated by `OIR_HOST_TOKEN` bound to `(session_id, cwd)`, and returns the ack or error as an MCP tool result.

The six tools match main-agent semantics (background jobs, immediate ack with `job_id`, report delivered later):

| Tool           | What it does                                                                                                                               |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `agent_prompt` | Start or continue a background subagent job (preset, `fresh` or `fork`); runs on worker threads via turn-independent `HostAgentService`    |
| `agent_steer`  | Send extra instructions to a running or queued subagent job                                                                                |
| `agent_kill`   | Cancel a subagent job's current turn (session kept; idempotent when idle)                                                                  |
| `peer_prompt`  | Start or continue a background peer job (supports `type: acp` and `type: oir` templates)                                                   |
| `peer_steer`   | Send extra instructions to a running peer job (native inject for `type: oir`; second `session/prompt` on the same session for `type: acp`) |
| `peer_kill`    | Cancel a peer job's current turn (session kept; idempotent when idle)                                                                      |

See [Subagents](/docs/subagents/) and [Peers](/docs/peers/) for detailed arguments and template rules.

## Report re-injection and streaming

After each `session/prompt` round settles, the daemon checks for newly appended reports and queued messages on the session:

- **Peer reports** (`peer_report`): formatted as `<peer-result job-id="…">` wrapping JSON (`status`, `report`, `transcript_path`, `usage`).
- **Subagent reports** (`agent_report`): formatted as `[subagent job <preset> · <status> · job_id <id>]` (plus `report: <path>` when a report file was written) followed by the report text.
- **Queued text**: text queued through `oir session queue` or `steer` is also sent as the next round's prompt; an idle Host session woken this way routes back into the Host loop by its `host:<template>` tag instead of a plain turn loop.

New reports from the round are merged into the next prompt sent to the harness. When the queue is empty but peer or subagent jobs are still running, the host loop waits up to **30 minutes** for them to complete before giving up.

For streaming output, ACP `session/update` notifications are translated into oir protocol `Line` values (reusing the existing CLI renderers):

- `agent_message_chunk` → `TextDelta` (concatenated into the round's `Result` `result` field)
- `tool_call` → `ToolCall`
- `tool_call_update` → `InnerToolCall` while in progress, `ToolResult` on `completed` / `failed`
- `agent_thought_chunk` → dropped from the stream (kept in the transcript)
- `usage_update` → accumulated into the round's usage
- End of round emits a `Result` line (`stop_reason` from the harness, or `cancelled` on cancellation)

Because ACP frames carry no turn id, turns on a single Host session run single-flight and queue in order.

## Sessions, store, and resume

- A Host session is a normal root oir session with DB `sessions.agent = "host:<template>"`, visible in `oir session list` (`idle` / `running` like regular sessions).
- Starting a fresh harness session appends a `host_session` event recording the template name and `harness_session_id`.
- Each settled round appends `user`, `assistant` (text + `tool_use` blocks, usage, `stop_reason`, model), and one `tool_result` event per completed tool call.
- Transcripts stay at `<temp_dir>/oir/peer-<session_id>-transcript.jsonl` (private file, same as peers); harness stderr stays in the sibling `peer-<session_id>-stderr.log` (private `0600`; request errors only echo the tail appended by that spawn).
- `--continue` / `-c` or `--session <id>` hitting a Host session requires the same template (otherwise it errors and hints using `--host <name>` on a new session); `--host` pointing at an existing non-Host session also errors.
- Resuming runs ACP `session/load` (passing the same `mcpServers`; kiro exception: `mcpServers: []`, reusing the workspace `mcp.json`) to continue the harness history without re-sending the host system prompt; if the harness refuses `session/load`, oir errors and asks you to start a new session.

## Cancellation

Cancelling a running round via `oir session stop <id>` (or Ctrl-C / cancel signal) sends ACP `session/cancel` with a **10-second** grace window before hard-killing the child process; the round finishes with `stop_reason: cancelled` and exit code **130** (same as a normal turn). In `-p` mode, a client disconnect also aborts the daemon run task and terminates the child process.

## Limitations and out of scope

- Global-layer `type: acp` templates only (the project layer allows `type: oir` only); must be paired with `-p` / `--print` (no interactive Host REPL yet).
- Single-flight queueing per session (ACP frames carry no turn id).
- No `shell` / `process` tools exposed over MCP (file and shell work uses the harness's native tools).
- Out of scope: remote host, cross-daemon execution, attaching to an existing session, `oir acp` server (see [Roadmap](/docs/roadmap/)), and live verification of other harnesses (agy is verified live; kiro v3 handshake, config options, workspace stdio MCP and `load_resource` are tested live, while the full delegation-call approval loop awaits testing due to rate limits; Claude Code only has its calling form rendered).
- A hard daemon kill or crash skips restoration, so `<cwd>/.kiro/settings/mcp.json` may retain a stale `oir` entry (its old token is unusable after restart); clean it up manually.

Related pages: [Peers](/docs/peers/), [Peer templates](/docs/peer-templates/), [Subagents](/docs/subagents/), [CLI reference](/docs/cli/).
