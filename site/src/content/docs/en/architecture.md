---

title: How it works
description: The three layers, default daemon mode, Turn lifecycle, session event store and session control, and context compaction.
order: 12
section: internals
---

# How it works

oir ties user input, model replies and tool calls together in a Turn loop; this page explains how the pieces cooperate conceptually, without internal code structure. Details for each topic live on their owning pages and are linked rather than repeated here.

## Three layers

| Layer  | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | Parses CLI arguments and config, sends every print-mode or interactive command to a lightweight per-config-dir local daemon, and renders streaming events plus the final result as CLI output.                                                                                                                                                                                                                                                                    |
| kernel | Runs the Turn loop and handles event storage and model requests, and integrates MCP, codemode, subagents and Peers (ACP / same-daemon oir peers).                                                                                                                                                                                                                                                                                                                 |
| tools  | Declares the 10 static built-in tool specs (6 local tools read / media_read / write / edit / bash / process, plus 3 `agent_*` and `codemode`; the 3 `peer_*` tools `peer_prompt` / `peer_steer` / `peer_kill` are declared dynamically by kernel when valid peer templates exist and the turn is not a `type: oir` peer session), executes the 6 local tools (`media_read`'s model call lives in kernel), and handles background processes and output truncation. |

The three layers interact only through plain data (tool call requests, tool results and tool specs); kernel and tools do not depend on client.

## Default daemon mode

The CLI process does not run Turns itself: every prompt / session command sends its arguments to a lightweight local daemon (~2 MB idle RSS) isolated per config directory. The daemon runs on a single-threaded `current_thread` Tokio runtime with a `LocalSet`, advancing sessions concurrently while sharing `Config`, `Bundle` (pre-assembled system prompt), `mcp::Supervisor`, per-DB `Store`, `Sessions` control state, and a lazily populated per-thread pool of QuickJS `AsyncRuntime`s (capped at 2). The daemon stays resident until explicitly stopped with `oir serve stop` (it flushes every store, then exits and removes its socket; on Windows the named pipe vanishes with the process); `oir serve start|restart|status` start, restart, or inspect it. See [Config location and schema](/docs/config-location/) for the config directory and daemon file locations, and [CLI reference](/docs/cli/) under Daemon mode for lifecycle and socket details.

## Turn lifecycle

Each Turn advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **Step loop** (no step limit):
   - Drain background work: dequeue up to `subagent_max_parallel` queued background subagents in FIFO order and run them **concurrently**, inject completed `<peer-result>` reports via `inject_completed_peer`, and inject `<bash-result>` for finished notify background shell jobs.
   - Compaction and model stream: rebuild messages through the incremental `MessageCache`; estimate tokens, compact first when the trigger derived from the model's `contextWindow` and effective output cap is reached and a trim boundary exists, and retry with condensed compaction if the request returns `Err(overflow)`, at most 2 times.
   - Write the result as an `assistant` event, recording usage (plus `ttft_ms` / `decode_ms` timings when text or thinking deltas were emitted).
   - On a `max_tokens` cutoff, unfinished tool calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - With no tool calls, check in order: apply any pending `steer` first (continuing immediately if present); then run `drain_background` (running up to `subagent_max_parallel` queued subagents concurrently and appending `agent_report` in completion order), then inject completed peer reports (`inject_completed_peer`) and finished notify background shell jobs as `<bash-result job-id="…">` (exit code/status and first line of `command` only — no output tail; continuing if injected), then wait for running notify background shell jobs (continuing when one finishes), then wait for running peer jobs via `wait_peer_jobs` (continuing when a report is ready); otherwise emit `TurnEnd` and finish.
   - With tool calls, execute each and write a tool result (dispatch order: `agent_prompt` / `agent_steer` / `agent_kill` → `peer_prompt` / `peer_steer` / `peer_kill` → `codemode` → `mcp__<server>__<tool>` → built-ins). Neither direct `agent_prompt` nor codemode `await tools.agent_prompt(...)` runs the child during tool dispatch: both enqueue a `PreparedAgent` and return an ack immediately (inside codemode, `AgentSlots` gates spawn prep by `subagent_max_parallel`), and `drain_background` runs batches of up to `subagent_max_parallel` queued jobs concurrently at the next step boundary or turn end (`agent_steer` / `agent_kill` forward instructions / cancel). `peer_prompt` likewise returns an ack immediately and runs in the background (independent `peer_max_parallel` slots, default 4), injecting `<peer-result>` at a later step boundary.
   - When the sliding window of tool calls (last 10 per session; both inner codemode calls and the outer `codemode` wrapper count as non-poll when `name != "process"`, while `process` `status`/`list` count as polls) holds 3 consecutive polls and the session has a running `notify: true` background job, the background-poll limit triggers at batch end: wait for the notify job to finish and continue the next step with the injected `<bash-result>`, or end with `poll_limit` if no running notify job remains (a 4th `status`/`list` in the same batch returns an error).
     Cancellation propagates to all child tasks and is checked at step start, while waiting for or reading the model stream, and before tool execution.

## Sessions and event store

oir stores each session as an immutable event tree in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head, never deleting events.

### Database and tables

- The database file is `oir.db` in the config directory (see [Config location and schema](/docs/config-location/) for its location and fallback).
- The database contains `sessions`, `events`, `mcp_catalog`, `blobs` and `projects` tables.
- Migrations run through `PRAGMA user_version` v1–v5: v1 adds parent_session / spawn_event / agent and an index to sessions, v2 creates `blobs`, v3 creates `projects`, v4 adds expires_ns / cache_scope / auth_hash to mcp_catalog, and v5 creates the `idx_sessions_cwd_created` index for the latest-session-per-cwd lookup.

### Append, head and paths

- Appends are queued in memory and immediately advance the in-memory head (`parent_id` points at the current head); the background flusher writes pending batches in one `IMMEDIATE` transaction, inserting events and updating `sessions.head`, reads merge unflushed events (read-your-writes), and the Turn end forces a flush.
- Event paths are read with a recursive CTE from leaf to root; the current head path is read the same way.
- An `assistant` event payload carries the content blocks, `stop_reason` and `usage` (persisting only `input_tokens` / `output_tokens`, without `cache_read_tokens` / `cache_write_tokens`); self-instrumented `ttft_ms` (request sent → first content/thinking delta) and `decode_ms` (first delta → stream end, milliseconds) are recorded only when a text or thinking delta is emitted, so tool-call-only steps and older data lack these two fields.
- Moving the head accepts a full id, prefix or suffix (real event ids are `e_` + 24 hex chars, 26 chars total); any non-empty input must be ≥4 characters (checked before lookup), while `""` clears `sessions.head` to `NULL`. It only moves the head, never deleting events, so rewind and branching are supported.

### Sessions and blobs

- Session records support create, read, list root sessions (root sessions only, newest `created_ns` first) and set title. New sessions (root and subagent share one generator) get an `s_` + 6 base36-char random id (8 chars), re-rolled on a store collision; ids are no longer time-ordered, ordering uses `created_ns`. Imported sessions may keep a specified id. Subagent sessions link to the parent Turn through the parent session, spawn event and agent fields; a fork child session can point its initial head at a parent event. A `type: oir` peer session is an ordinary root session (`id = job_id`, DB `sessions.agent = peer:<template name>`, visible in `oir session list` with title `peer <template name>`), but is excluded from `oir -c`'s latest-session lookup.
- Content blobs are deduplicated by SHA-256 (lowercase hex) as the key and can be fetched by hash.

### Session selection and control

| Command                            | Behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir -p "message"`                 | One-shot (print mode, core workflow): run a single turn, print per `--output-format`, then exit; non-text output formats are only available here.                                                                                                                                                                                                                                                                                                                                                     |
| Default (`oir "message"`)          | Interactive mode: run the prompt if given, then enter the loop; each run starts a new session unless `-c` continues the latest session for the cwd or `--session <id>` names one.                                                                                                                                                                                                                                                                                                                     |
| `--session <id>`                   | Uses that session (resume if it exists, create it with that id if not); `--work-dir <path>` sets the cwd for this run (session cwd and prompt/tool cwd).                                                                                                                                                                                                                                                                                                                                              |
| `oir session list`                 | One line per session (capped at 1,000 rows): id, `running` / `idle`, created/updated, title (or cwd).                                                                                                                                                                                                                                                                                                                                                                                                 |
| `oir session show <id>`            | Key/value block: id, title, cwd, created/updated, events, state, last stop_reason, model, usage totals, cost, stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Note: persisted `assistant` events store only `input_tokens`/`output_tokens` (and `compaction` events are skipped), so `cache_read` and `cache_write` are always `0` and cost excludes cache tokens; full cache usage and cost appear in the `json`/`stream-json` result. |
| `oir session steer <id> <text...>` | Injects a user message into the running turn at the next step boundary; on an idle session behaves like `queue`.                                                                                                                                                                                                                                                                                                                                                                                      |
| `oir session queue <id> <text...>` | Delivers the message after the current turn ends and starts a new turn.                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `oir session stop <id>`            | Cancels the running turn and clears pending `steer`/`queue` (`stop` itself prints `stopped <id>` and exits 0, or 1 if idle); the cancelled Run process ends with `stop_reason: cancelled` and exit 130; the session stays resumable.                                                                                                                                                                                                                                                                  |

A Run for a session that already has a running turn returns an error. After a turn ends, non-empty queued messages start the next turn on the same connection; steer events are persisted as `steer` events and rendered to the model as user messages.

## Context compaction

- The trigger derives from the model's `contextWindow` and the effective output cap (`max_tokens` when non-zero, else the model's `maxTokens`; no longer a config key — removed keys are listed under [Configuration guide](/docs/configuration/)): reserve that output cap (falling back to the full window if the cap ≥ window), take 75% of what remains below a 512k window (decimal `512_000`) and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; a window of 0 disables compaction (the config `contextWindow` must be a positive integer).
- Examples: 128,000 window / 16,384 output → 83,712; 200,000 / 16,384 → 137,712; 1,048,576 (1 MiB) / 384,000 → 332,288 (decimal 1,000,000 / 384,000 → 308,000).
- The compaction result is written as a `compaction` event (with summary, keep start, mode, etc.); when messages are rebuilt later, the summary is merged with the visible history after the keep start.

The threshold is above. Token estimation anchors on the latest model reply's usage; cached compaction reuses the system prompt, tool definitions and history and appends a compaction instruction (summary budget 32,000 tokens), automatically falling back to condensed compaction on overflow (empty tools and a trimmed plain-text transcript, budget half of estimated `request_bytes` tokens capped at 120,000 tokens); the summary is written as a `compaction` event, replayed as `<conversation-summary>` merged with the visible history (keep budget is the minimum of 20,000 tokens, threshold/8 and estimate/4), and makes the incremental `MessageCache` fall back to full replay.

## Host mode

When `--host <TEMPLATE>` is passed (with `-p`), `session_run` dispatches into the Host loop (`host_run` / `host_round` / `host_report` / `host_update` / `host_tool` / `host_agent` / `host_tokens` / `host_http` / `host_http_rpc` / `host_session`) instead of the local LLM Turn loop:

- **Start and resume**: new sessions are tagged `sessions.agent = "host:<TEMPLATE>"` and record a `host_session` metadata event (`harness_session_id`); fresh startup passes an http `mcpServers` entry `{type: "http", name: "oir", url: "http://127.0.0.1:<port>/mcp", headers: [Authorization: Bearer <token>]}` in `session/new`, pointing at the daemon's loopback HTTP MCP endpoint (`host_http` / `host_http_rpc`; the token is bound to `(session_id, cwd)`, `POST /mcp` handles `initialize` / `tools/list` / `tools/call`, `GET /mcp` replies 405, `DELETE /mcp` replies 200); `-c` / `-s` resume through ACP `session/load` with the same http `mcpServers` entry; every harness uses the same form (see [Host mode](/docs/host/)).
- **Prompt and tool surface**: the first round of a fresh session prepends `host_system_prompt` (containing `<oir-mcp>`, **without `<codemode>`**); `peer_*` reuses the existing peer job registry and `agent_*` runs through the turn-independent `HostAgentService` (one worker thread per job).
- **Re-injection, streaming, and store**: `host_update` translates ACP `session/update` notifications into protocol `Line` values (single-flight queueing); each settled round appends `user`, `assistant`, and `tool_result` events, and `host_report` merges new `peer_report` / `agent_report` events into the next round's prompt (waiting up to 30 minutes while jobs are still running). An idle Host session woken by `oir session queue` / `steer` also routes back into the Host loop by its `sessions.agent` `host:<TEMPLATE>` tag (missing or non-`acp` template errors instead of starting a plain turn).

See [Host mode](/docs/host/) for usage and limitations.

## codemode sandbox

Execution model and limits are in the [codemode sandbox](/docs/codemode/).

## Model calls

The four wire APIs, credentials and retry policy are in [Models and providers](/docs/models/).

## Tool execution

Tool calls have no permission gate: parsed calls execute directly. Subagents have no built-in template: presets come only from global and project `agents/*.md`, and `agent_prompt` for a new job must name a `preset`; with no templates (or when the current turn may not spawn) the three `agent_*` tools are not declared. System prompt assembly order is in [codemode sandbox](/docs/codemode/) (subagents get `base` + `<active_agent name="…"/>` + template body + `<codemode>` + inherited `<project_context>` and `<cwd>`, without root-only `append_system_prompt*`).

## Extension surfaces and roadmap

- **Host mode** is in [Host mode](/docs/host/).
- **Subagents** are in [Subagents](/docs/subagents/).
- **Peers** are in [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/).
- **MCP** is in [MCP](/docs/mcp/).
- **Planned directions** are in the [Roadmap](/docs/roadmap/).

**skills** and **commands** (custom slash commands) are deliberately not implemented because oir is built around being lightweight and print-mode-first; neither is a TODO (see [Quick start](/docs/getting-started/)).
