---

title: How it works
description: The three layers, the Turn lifecycle, event storage, context compaction, the codemode sandbox and extension surfaces.
order: 2
section: runtime
---

# How it works

oir ties user input, model replies and tool calls together in a Turn loop; this page explains how the pieces cooperate conceptually, without internal code structure.

## Three layers

| Layer  | Responsibility                                                                                                                                                    |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | Parses CLI arguments and config, sends every headless command to a per-config-dir local daemon, and renders streaming events plus the final result as CLI output. |
| kernel | Runs the Turn loop, handles permission decisions, event storage and model requests, and integrates hooks, MCP, codemode and subagents.                            |
| tools  | Provides the four built-in tools read / write / edit / bash, plus background processes and output truncation.                                                     |

The three layers interact only through plain data (tool call requests, tool results and tool classes); kernel and tools do not depend on client.

## Default daemon mode

The CLI process does not run Turns itself: every `-p` command packages its arguments and sends them to a local daemon isolated per config directory (Unix domain socket + JSON-lines). Inside the daemon each session runs concurrently and shares process resources (tokio runtime, HTTP client, tool registry, executable pages). The daemon stays active while any session runs; after the last session ends it stays alive for 1 hour (overridable with `OIR_DAEMON_IDLE_MS`) before exiting cleanly and removing its socket. The first call auto-spawns the daemon; if the daemon is absent or crashes, the next call starts a fresh one.

## Turn lifecycle

Each Turn advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **Pre-hooks**: the first entry triggers `session_start`; every prompt triggers `user_prompt`, where `block` rewinds head and ends the Turn, and `context` is injected as a context event.
3. **Step loop** (default cap `max_steps = 200`):
   - Drain background work: run queued background subagents by `max_parallel` and collect finished background shell jobs.
   - Compaction and model stream: estimate tokens, compact first when the trigger derived from the model's `contextWindow` and `maxTokens` is reached, and retry with stronger compaction if the request overflows, at most 2 times.
   - Write the result as an `assistant` event and record usage.
   - On a `max_tokens` cutoff, unfinished tool calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - With no tool calls, run stop hooks (consecutive cap 8); without `continue`, drain background work, emit `TurnEnd` and finish.
   - With tool calls, execute each and write a tool result: `agent` recursively runs a subagent; `codemode` passes the permission gate on the outside and then gates every inner call individually (an `await tools.agent(...)` inside a script runs a subagent asynchronously, bounded by `subagent_max_parallel`, and waiting does not consume the script's timeout budget); MCP tools are named `mcp__<server>__<tool>`; everything else goes to the built-in tools.
4. **Steps exhausted**: drain background work, fire the `turn_end` notification, and end with `max_steps`.

Cancellation propagates to all child tasks and is checked at step start, while waiting for or reading the model stream, and before tool execution.

## Event storage

Sessions are stored as an event-sourced tree in SQLite: the database lives at `<config dir>/oir.db` by default, and `--no-save` uses an independent `:memory:` store per session. Concurrent sessions share one database and serialize writes through `busy_timeout`. Appending an event atomically moves head; switching branches only moves head without deleting existing events; content blobs are deduplicated by SHA-256. See [Sessions and event store](/docs/sessions/).

## Context compaction

The compaction trigger derives from the model's `contextWindow` and `maxTokens` (OIR-79; no longer a config key): reserve `maxTokens` for the output, take 75% of what remains below a 512k window and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; an unknown window (0) disables compaction. Tokens are estimated against the most recent model reply's usage as anchor. Cached compaction reuses the system prompt, tool definitions and history and appends a compaction instruction (summary budget 32,000 tokens); on overflow it switches to condensed compaction and builds a trimmed plain-text transcript. The summary is written as a `compaction` event and replayed as `<conversation-summary>` merged with the visible history; the keep budget takes the minimum of 20,000 tokens, threshold/8 and estimate/4.

## codemode sandbox

Each codemode call creates a fresh JavaScript runtime, with a default 64 MiB heap and 60 s wall-clock timeout. Scripts can access `console`, `text(v)`, the full tool list and the `tools` proxy; the outer call passes the permission gate first, and every inner tool call passes the gate again individually. `tools.agent(input)` returns a Promise that can be awaited or fanned out with `Promise.all`; ordinary tools stay on the synchronous fast path, concurrency is bounded by `subagent_max_parallel` (FIFO queueing beyond it), and time spent waiting on a subagent does not consume the script's 60-second budget.

## Model calls

The configured model selects one of four wire APIs (anthropic, openai-compatible, responses, gemini): the model id resolves through the `models` table to its provider's api, base_url and credential, which comes from that provider's `api_key` or `api_key_env`. Streaming requests retry up to 8 times, and only before any output delta has been produced. See [Models and providers](/docs/models/).

## Permission decisions

There is a single permission decision point: apply hard limits first (read-only rejects writes/shell/MCP; protected sensitive directories are rejected; normalized paths prevent escapes), then let rules apply deny > ask > allow over the permission mode. Writes are constrained by `write_roots` (default current directory); Ask mode auto-allows reads while writes/shell/MCP need to ask; Yolo allows everything, but hard limits and deny rules still apply. Headless has no interactive confirmer, so Ask and Review return an error tool result.

Rules are written `tool` or `tool(spec)`: shell compound commands are split and checked per segment, command substitution and redirection are never allowed through allow; paths use glob matching; web_fetch supports `domain:host`.

## Extension surfaces

- **hooks**: six lifecycle events (`session_start` / `user_prompt` / `before_tool` / `after_tool` / `stop` / `notification`) receive stdin JSON plus environment-variable context; exit 0 is success, exit 2 blocks or continues; answers can contain context, block/deny, input, content, append and continue.
- **MCP**: connects over stdio or HTTP, snapshots the tool catalog at startup, and supports tools, resources and prompts.
- **skills and commands**: `SKILL.md` files are registered and expanded as slash commands; commands and skills load from the config directory and project directory.
