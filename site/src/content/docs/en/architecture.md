---

title: How it works
description: The three layers, default daemon mode and the Turn lifecycle; other topics link to their owning pages.
order: 2
section: runtime
---

# How it works

oir ties user input, model replies and tool calls together in a Turn loop; this page explains how the pieces cooperate conceptually, without internal code structure. Details for each topic live on their owning pages and are linked rather than repeated here.

## Three layers

| Layer  | Responsibility                                                                                                                                                    |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | Parses CLI arguments and config, sends every headless command to a per-config-dir local daemon, and renders streaming events plus the final result as CLI output. |
| kernel | Runs the Turn loop and handles event storage and model requests, and integrates hooks, MCP, codemode and subagents.                                               |
| tools  | Provides the six local built-in tools read / media_read / write / edit / bash / process, plus background processes and output truncation.                         |

The three layers interact only through plain data (tool call requests, tool results and tool specs); kernel and tools do not depend on client.

## Default daemon mode

The CLI process does not run Turns itself: every prompt / session command sends its arguments to a local daemon isolated per config directory, and inside the daemon each session runs concurrently and shares process resources (tokio runtime, HTTP client, tool registry, executable pages). The daemon stays resident until explicitly stopped with `oir serve stop` (it flushes every store, then exits and removes its socket; on Windows the named pipe vanishes with the process); `oir serve start|restart|status` start, restart or inspect it. See [Config location and schema](/docs/config-location/) for the config directory and daemon file locations, and [CLI reference](/docs/cli/) under Daemon mode for lifecycle and socket details.

## Turn lifecycle

Each Turn advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **Pre-hooks**: the first entry triggers `session_start`; every prompt triggers `user_prompt`, where `block` rewinds head and ends the Turn, and `context` is injected as a context event.
3. **Step loop** (no step limit):
   - Drain background work: run queued background subagents by `max_parallel` and collect finished background shell jobs.
   - Compaction and model stream: estimate tokens, compact first when the trigger derived from the model's `contextWindow` and `maxTokens` is reached, and retry with stronger compaction if the request overflows, at most 2 times.
   - Write the result as an `assistant` event, recording usage plus `ttft_ms` / `decode_ms` timings.
   - On a `max_tokens` cutoff, unfinished tool calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - With no tool calls, run stop hooks (consecutive cap 8); without `continue`, first wait for running notify background shell jobs (if one finishes, inject `<bash-result>` carrying the exit code and output tail and continue the next step), then drain background work, emit `TurnEnd` and finish.
   - With tool calls, execute each and write a tool result: `agent_prompt` recursively runs a subagent (`agent_steer`/`agent_kill` forward instructions / cancel); `codemode` dispatches every inner call directly (an `await tools.agent_prompt(...)` inside a script runs a subagent asynchronously, bounded by `subagent_max_parallel`; the call acks at once and the report arrives later); MCP tools are named `mcp__<server>__<tool>`; everything else goes to the built-in tools.
   - When the sliding window of tool calls (last 10 per session; inner codemode calls count, the outer codemode wrapper does not) holds 3 consecutive `process` `status`/`list` calls and the session has a running notify background job, the background-poll limit triggers: wait for the notify job to finish and continue the next step with the injected `<bash-result>`, or end with `poll_limit`.
Cancellation propagates to all child tasks and is checked at step start, while waiting for or reading the model stream, and before tool execution.

## Event storage

The event tree, branching, session control (steer/queue/stop) and blob deduplication rules are in [Sessions and event store](/docs/sessions/).

## Context compaction

The compaction threshold is in [Sessions and event store](/docs/sessions/) under Compaction threshold. Token estimation anchors on the latest model reply's usage; cached compaction reuses the system prompt, tool definitions and history and appends a compaction instruction (summary budget 32,000 tokens), while overflow switches to condensed compaction and builds a trimmed plain-text transcript; the summary is written as a `compaction` event and replayed as `<conversation-summary>` merged with the visible history, and the keep budget takes the minimum of 20,000 tokens, threshold/8 and estimate/4.

## codemode sandbox

Execution model and limits are in the [codemode sandbox](/docs/codemode/).

## Model calls

The four wire APIs, credentials and retry policy are in [Models and providers](/docs/models/).

## Tool execution

Tool calls have no permission gate (OIR-90 removed the permission system): parsed calls execute directly; `before_tool` / `after_tool` hooks only wrap built-in tool dispatch (the outer codemode call, `agent_prompt` / `agent_steer` / `agent_kill` and MCP do not go through them).

## Extension surfaces

- **hooks** are in [Hooks](/docs/hooks/).
- **MCP** is in [MCP](/docs/mcp/).
