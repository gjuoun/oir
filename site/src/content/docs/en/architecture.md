---

title: How it works
description: The three layers, default daemon mode and the Turn lifecycle; other topics link to their owning pages.
order: 2
section: runtime
---

# How it works

oir ties user input, model replies and tool calls together in a Turn loop; this page explains how the pieces cooperate conceptually, without internal code structure. Details for each topic live on their owning pages and are linked rather than repeated here.

## Three layers

| Layer  | Responsibility                                                                                                                                                                                                                                                          |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | Parses CLI arguments and config, sends every headless command to a per-config-dir local daemon, and renders streaming events plus the final result as CLI output.                                                                                                       |
| kernel | Runs the Turn loop and handles event storage and model requests, and integrates hooks, MCP, codemode and subagents.                                                                                                                                                     |
| tools  | Declares all 10 built-in tool specs (6 local tools read / media_read / write / edit / bash / process, plus 3 `agent_*` and `codemode`), executes the 6 local tools (`media_read`'s model call lives in kernel), and handles background processes and output truncation. |

The three layers interact only through plain data (tool call requests, tool results and tool specs); kernel and tools do not depend on client.

## Default daemon mode

The CLI process does not run Turns itself: every prompt / session command sends its arguments to a local daemon isolated per config directory. The daemon runs on a single-threaded `current_thread` Tokio runtime with a `LocalSet`, advancing sessions concurrently while sharing `Config`, `Bundle` (pre-assembled system prompt and hooks), `mcp::Supervisor`, per-DB `Store`, `Sessions` control state, and a lazily populated per-thread pool of QuickJS `AsyncRuntime`s (capped at 2). The daemon stays resident until explicitly stopped with `oir serve stop` (it flushes every store, then exits and removes its socket; on Windows the named pipe vanishes with the process); `oir serve start|restart|status` start, restart or inspect it. See [Config location and schema](/docs/config-location/) for the config directory and daemon file locations, and [CLI reference](/docs/cli/) under Daemon mode for lifecycle and socket details.

## Turn lifecycle

Each Turn advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **Pre-hooks**: `session_start` fires only on root turns (`depth == 0`) on the first entry for that session in this process; `user_prompt` triggers when the prompt is non-empty, where `block` rewinds head and ends the Turn with `steps: 0` / `stop_reason: "blocked"` (emitting `TurnEnd` and the `turn_end` notification), and `context` is injected as a context event.
3. **Step loop** (no step limit):
   - Drain background work: run queued background subagents sequentially in FIFO order (at most `subagent_max_parallel` per drain), and inject `<bash-result>` for finished notify background shell jobs.
   - Compaction and model stream: rebuild messages through the incremental `MessageCache`; estimate tokens, compact first when the trigger derived from the model's `contextWindow` and effective output cap is reached and a trim boundary exists, and retry with condensed compaction if the request returns `Err(overflow)`, at most 2 times.
   - Write the result as an `assistant` event, recording usage (plus `ttft_ms` / `decode_ms` timings when text or thinking deltas were emitted).
   - On a `max_tokens` cutoff, unfinished tool calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - With no tool calls, check in order: apply any pending `steer` first (continuing immediately if present); run stop hooks only when `stop_reason` is `end_turn` (consecutive cap 8); without `continue`, run `drain_background` first (running queued subagents sequentially and appending `agent_report`), then inject finished notify background shell jobs as `<bash-result job-id="…">` (exit code/status and first line of `command` only — no output tail; continuing if injected), then wait for running notify background shell jobs (continuing when one finishes); otherwise emit `TurnEnd`, fire root-only `notify_turn_end` and finish.
   - With tool calls, execute each and write a tool result (dispatch order: `agent_prompt` / `agent_steer` / `agent_kill` → `codemode` → `mcp__<server>__<tool>` → built-ins). Neither direct `agent_prompt` nor codemode `await tools.agent_prompt(...)` runs the child during tool dispatch: both enqueue a `PreparedAgent` and return an ack immediately (inside codemode, `AgentSlots` gates spawn prep by `subagent_max_parallel`), and `drain_background` executes queued jobs sequentially at the next step boundary or turn end (`agent_steer` / `agent_kill` forward instructions / cancel).
   - When the sliding window of tool calls (last 10 per session; both inner codemode calls and the outer `codemode` wrapper count as non-poll when `name != "process"`, while `process` `status`/`list` count as polls) holds 3 consecutive polls and the session has a running `notify: true` background job, the background-poll limit triggers at batch end: wait for the notify job to finish and continue the next step with the injected `<bash-result>`, or end with `poll_limit` if no running notify job remains (a 4th `status`/`list` in the same batch returns an error).
     Cancellation propagates to all child tasks and is checked at step start, while waiting for or reading the model stream, and before tool execution.

## Event storage

The event tree, branching, session control (steer/queue/stop) and blob deduplication rules are in [Sessions and event store](/docs/sessions/).

## Context compaction

The compaction threshold is in [Sessions and event store](/docs/sessions/) under Compaction threshold. Token estimation anchors on the latest model reply's usage; cached compaction reuses the system prompt, tool definitions and history and appends a compaction instruction (summary budget 32,000 tokens), automatically falling back to condensed compaction on overflow (empty tools and a trimmed plain-text transcript, budget half of estimated `request_bytes` tokens capped at 120,000 tokens); the summary is written as a `compaction` event, replayed as `<conversation-summary>` merged with the visible history (keep budget is the minimum of 20,000 tokens, threshold/8 and estimate/4), and makes the incremental `MessageCache` fall back to full replay.

## codemode sandbox

Execution model and limits are in the [codemode sandbox](/docs/codemode/).

## Model calls

The four wire APIs, credentials and retry policy are in [Models and providers](/docs/models/).

## Tool execution

Tool calls have no permission gate (OIR-90 removed the permission system): parsed calls execute directly; `before_tool` / `after_tool` hooks only wrap dispatched built-in tools (including inner codemode calls; the outer `codemode` call, `agent_prompt` / `agent_steer` / `agent_kill` and MCP do not go through them; `media_read`'s `after_tool` runs after image loading and before the vision model answer; notices from these two events are dropped). System prompt assembly order is in [codemode sandbox](/docs/codemode/) (subagents get only `base` + template body + `<codemode>`).

## Extension surfaces

- **hooks** are in [Hooks](/docs/hooks/).
- **MCP** is in [MCP](/docs/mcp/).
