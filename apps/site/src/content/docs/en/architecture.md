---

title: How it works
description: The three layers, default daemon mode, Turn lifecycle, session event store and session control, and context compaction.
order: 12
section: internals
---

# How it works

oir ties user input, model replies and tool calls together in a Turn loop; this page explains how the pieces cooperate conceptually, without internal code structure. Details for each topic live on their owning pages and are linked rather than repeated here.

## Three layers

| Layer  | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | Parses CLI arguments and config, sends every print-mode or interactive command to a lightweight per-config-dir local daemon, and renders streaming events plus the final result as CLI output.                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| kernel | Runs the Turn loop and handles event storage and model requests, and integrates MCP, codemode, subagents and Peers (ACP external peers).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| tools  | Keeps 12 built-in specs in a static table (5 local execution tools read / media_read / write / edit / bash, 3 `job_*`, 3 `agent_*`, and 1 `codemode`); the model is given only top-level `codemode`, while the kernel builds script-reachable specs from the allowlist, valid subagent templates (which supply dynamic descriptions and schemas for the 3 `agent_*` tools), and valid peer templates (which add the 3 tools `peer_prompt` / `peer_steer` / `peer_kill`), and the tools layer directly executes the 5 local tools (`media_read`'s model call lives in kernel), and handles background processes and output truncation. |

The three layers interact only through plain data (tool call requests, tool results and tool specs); kernel and tools do not depend on client.

## Default daemon mode

The CLI process does not run Turns itself: every prompt / session command sends its arguments to a lightweight local daemon (~2 MB idle RSS) isolated per config directory. The daemon runs on a single-threaded `current_thread` Tokio runtime with a `LocalSet`, advancing sessions concurrently while sharing `Config`, `Bundle` (pre-assembled system prompt), `mcp::Supervisor`, per-DB `Store`, `Sessions` control state, and a lazily populated per-thread pool of QuickJS `AsyncRuntime`s (capped at 2). The daemon stays resident until explicitly stopped with `oir serve stop` (it flushes every store, then exits and removes its socket; on Windows the named pipe vanishes with the process); `oir serve start|restart|status|list` start, restart, or inspect it. Each profile's daemon also serves a read-only HTTP+SSE observation API on `127.0.0.1` (OS-assigned port; token and port are discovered through the `~/.oir/daemon.json` registry) — see [HTTP and SSE read-only API](/docs/http-api/). See [Config location and schema](/docs/config-location/) for the config directory and daemon file locations, and [CLI reference](/docs/cli/) under Daemon mode for lifecycle and socket details.

## Turn lifecycle

Each Turn advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **Step loop** (no step limit):
   - Drain background work: wait for this session's notify subagent jobs to settle (they run concurrently on independent executor threads), inject completed `<peer-result>` reports via `inject_completed_peer`, and inject `<bash-result>` for finished notify background shell jobs.
   - Compaction and model stream: rebuild messages through the incremental `MessageCache`; estimate tokens, compact first when the trigger derived from the model's `contextWindow` and effective output cap is reached and a trim boundary exists, and retry with condensed compaction if the request returns `Err(overflow)`, at most 2 times.
   - Write the result as an `assistant` event, recording usage (plus `ttft_ms` / `decode_ms` timings when text or thinking deltas were emitted).
   - On a `max_tokens` cutoff, unfinished tool calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - With no tool calls, check in order: apply any pending `steer` first (continuing immediately if present); then wait for this session's notify subagent jobs to settle and append their `<agent-result job-id="…" name="…" outcome="…">` `context` events (body is the report itself), then inject completed peer reports (`inject_completed_peer`, `<peer-result job-id="…" name="…" outcome="…">` `context` events) and finished notify background shell jobs as `<bash-result job-id="…">` (exit code/status, first line of `command`, and the last 50 lines / ≤6,000 chars of output; continuing if injected), then wait for running notify background shell jobs (continuing when one finishes), then wait for running peer jobs via `wait_peer_jobs` (continuing when a report is ready); otherwise emit `TurnEnd` and finish.
   - With tool calls, execute each and write a tool result (dispatch order: `agent_prompt` / `agent_steer` / `agent_kill` → `peer_prompt` / `peer_steer` / `peer_kill` → `codemode` → `mcp__<server>__<tool>` → built-ins). Neither direct `agent_prompt` nor codemode `await tools.agent_prompt(...)` runs the child during tool dispatch: both submit the prepared `PreparedAgent` to the independent executor and return an ack immediately (after waiting FIFO for a slot in the one daemon-wide counter, inside codemode too); executor threads run jobs concurrently and reports are injected at a later step boundary (`agent_steer` / `agent_kill` forward instructions / cancel). `peer_prompt` likewise returns an ack immediately and runs in the background (independent `peer_max_parallel` slots, default 10), injecting `<peer-result>` at a later step boundary.
   - When the sliding window of tool calls (last 10 per session; inner codemode calls count while the outer `codemode` wrapper does not; the primary poll tools are `job_list` / `job_status`, while other tools count as non-polls) holds 5 polls in the last 10 calls and the session has a running `notify: true` background job, the poll limit triggers at batch end and ends the turn with `poll_limit` (it does not wait for the notify job; the runner wakes a later turn with the injected `<bash-result>`; with a live notify job the 5th query returns an error; with no live notify job it never triggers).
     Cancellation propagates to all child tasks and is checked at step start, while waiting for or reading the model stream, and before tool execution.

## Sessions and event store

oir stores each session as an immutable event tree in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head, never deleting events. Event ids and per-session seqs are leased integers (crash gaps are never reused), and the flusher maintains session aggregates plus a jobs projection in the same transaction as the event inserts.

### Database and tables

- The database file is `oir.db` in the config directory (see [Config location and schema](/docs/config-location/) for its location and fallback).
- The database contains `sessions`, `events`, `mcp_catalog`, `blobs` and `projects` tables.
- The schema is PRAGMA user_version = 2 (16 KiB pages): sessions, events, blobs, projects, mcp_catalog, counters and jobs are created in one go. A v7 legacy database (≤0.0.14) auto-migrates to v2 on open in one atomic temp-file replace (integer ids/seq/depth, session aggregates, profile from the opening daemon's config profile, jobs projection rebuilt from payloads, blobs/projects/mcp_catalog copied, v7 payloads kept as-is); other versions stay refused. idx_sessions_cwd_created serves the latest-session-per-cwd lookup; idx_jobs_root serves per-root job rows (spawn events open a row, job_ref events replay its status, child-session events bump n_events).

### Append, head and paths

- Appends are queued in memory and immediately advance the in-memory head (`parent_id` points at the current head); the background flusher writes pending batches in one `IMMEDIATE` transaction, inserting events and updating `sessions.head`, reads merge unflushed events (read-your-writes), and the Turn end forces a flush.
- Event paths are read with a recursive CTE from leaf to root; the current head path is read the same way.
- An `assistant` event payload carries the content blocks, `stop_reason` and `usage` (persisting only `input_tokens` / `output_tokens`, without `cache_read_tokens` / `cache_write_tokens`); self-instrumented `ttft_ms` (request sent → first content/thinking delta) and `decode_ms` (first delta → stream end, milliseconds) are recorded only when a text or thinking delta is emitted, so tool-call-only steps and older data lack these two fields.
- Moving the head accepts only a full integer event id (flush first, then verify it belongs to the session). It only moves the head, never deleting events, so rewind and branching are supported; cursor reads use events_after_seq (per-session seq) and events_after_id (global id).

### Sessions and blobs

- Session records support create, read, list root sessions (root sessions only, newest `created_ns` first) and set title. New sessions (root and subagent share one generator) get an `s_` + 6 base36-char random id (8 chars), re-rolled on a store collision; ids are no longer time-ordered, ordering uses `created_ns`. Imported sessions may keep a specified id. Subagent sessions link to the parent Turn through the parent session, spawn event and agent fields; a fork child session can point its initial head at a parent event.
- Content blobs are deduplicated by SHA-256 (lowercase hex) as the key and can be fetched by hash.

### Session selection and control

| Command                            | Behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir -p "message"`                 | One-shot (print mode, core workflow): run a single turn, print per `--output-format`, then exit; non-text output formats are only available here.                                                                                                                                                                                                                                                                                                                                                     |
| Default (`oir "message"`)          | Interactive mode: run the prompt if given, then enter the loop; each run starts a new session unless `-c` continues the latest session for the cwd or `--session <id>` names one.                                                                                                                                                                                                                                                                                                                     |
| `--session <id>`                   | Uses that session (resume if it exists, create it with that id if not); `--work-dir <path>` sets the cwd for this run (session cwd and prompt/tool cwd).                                                                                                                                                                                                                                                                                                                                              |
| `oir session list`                 | One line per session (capped at 1,000 rows): id, `running` / `idle`, created/updated, title (or cwd).                                                                                                                                                                                                                                                                                                                                                                                                 |
| `oir session show <id>`            | Key/value block: id, title, cwd, created/updated, events, state, last stop_reason, model, usage totals, cost, stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Note: persisted `assistant` events store only `input_tokens`/`output_tokens` (and `compaction` events are skipped), so `cache_read` and `cache_write` are always `0` and cost excludes cache tokens; full cache usage and cost appear in the `json`/`stream-json` result. |
| `oir session steer <id> <text...>` | Injects a user message into the running turn at the next step boundary; on an idle session it errors and points at `oir -s <id> -p "…"` to resume.                                                                                                                                                                                                                                                                                                                                                    |
| `oir session queue <id> <text...>` | Delivers the message after the current turn ends; on an idle session it errors and points at `oir -s <id> -p "…"` to resume.                                                                                                                                                                                                                                                                                                                                                                          |
| `oir session stop <id>`            | Cancels the running turn and clears pending `steer`/`queue` (`stop` itself prints `stopped <id>` and exits 0, or 1 if idle); the cancelled Run process ends with `stop_reason: cancelled` and exit 130; the session stays resumable.                                                                                                                                                                                                                                                                  |

A Run for a session that already has a running turn returns an error. After a turn ends, non-empty queued messages start the next turn on the same connection; steer events are persisted as `steer` events and rendered to the model as user messages.

## Context compaction

- The trigger derives from the model's `contextWindow` and the effective output cap (`max_tokens` when non-zero, else the model's `maxTokens`; no longer a config key — removed keys are listed under [Configuration guide](/docs/configuration/)): reserve that output cap (falling back to the full window if the cap ≥ window), take 75% of what remains below a 512k window (decimal `512_000`) and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; a window of 0 disables compaction (the config `contextWindow` must be a positive integer).
- Examples: 128,000 window / 16,384 output → 83,712; 200,000 / 16,384 → 137,712; 1,048,576 (1 MiB) / 384,000 → 332,288 (decimal 1,000,000 / 384,000 → 308,000).
- The compaction result is written as a `compaction` event (with summary, keep start, mode, etc.); when messages are rebuilt later, the summary is merged with the visible history after the keep start.

The threshold is above. Token estimation anchors on the latest model reply's usage; cached compaction reuses the system prompt, tool definitions and history and appends a compaction instruction (summary budget 32,000 tokens), automatically falling back to condensed compaction on overflow (empty tools and a trimmed plain-text transcript, budget half of estimated `request_bytes` tokens capped at 120,000 tokens); the summary is written as a `compaction` event, replayed as `<conversation-summary>` merged with the visible history (keep budget is the minimum of 20,000 tokens, threshold/8 and estimate/4), and makes the incremental `MessageCache` fall back to full replay.

## codemode sandbox

Execution model is in the [codemode sandbox](/docs/codemode/); limits are in the "System prompt and codemode limits" section below.

## Model calls

The four wire APIs, credentials and retry policy are in [Models and providers](/docs/models/).

## Tool execution

Tool calls have no permission gate: parsed calls execute directly. Subagents have no built-in template: presets come only from global and project `agents/*.md`, and `agent_prompt` for a new job must name a `preset`; with no templates (or when the current turn may not spawn) the three `agent_*` tools are not declared. System prompt assembly order is in the "System prompt and codemode limits" section below.

## Background jobs and poll limit

- `bash` waits synchronously for up to 30 seconds by default (known-long commands such as `cargo test/build/check/clippy` and `scripts/check.sh` use a 5-second probe). If the command is still running at the deadline, it becomes a background job and keeps running. `background: true` returns `[job <id> pid <n>]` at once.
- `bash` accepts an optional per-call `timeout_ms` (foreground and background, counted from start). On expiry it kills the process group and settles as cancelled / outcome=timeout. A foreground expiry returns the timeout as the tool result and injects no extra `<bash-result>` (without `timeout_ms`, the 30-second deadline still moves the command to the background).
- When a background job finishes, its result arrives in a later step as `<bash-result job-id="…">`. Do not poll. Wait for it.
- `job_list` lists only this session's jobs. `job_status` reads the output tail (agent and peer tails are read live from the child session). `job_kill` terminates a job and the jobs it owns, discards queued steers and stale pending results, and leaves the parent one cancelled report.
- Poll limit: the primary poll tools are `job_list` and `job_status`. It triggers when 5 of the last 10 tool calls are job queries and the session has a running `notify: true` background job. With no running notify job, it never triggers.
- A job started with `notify: false` does not wake the session when it finishes. This suits long-running servers and watchers. Such a job belongs to the session that started it and is killed when that child session exits.

Source page: [Built-in tools](/docs/tools/).

## Tool output truncation

- When a `read`, `bash`, `job_status`, `codemode`, or MCP result exceeds 50,000 bytes, the full output is saved under `tool-output/<session>/` in the config directory, and the tool returns only a head/tail preview and the file path.
- Shell results (`bash`, `job_*`) keep the first 4 KiB and last 12 KiB. File, codemode, and MCP results keep the first 12 KiB and last 4 KiB.
- To read the rest, page through the file with `read` or search it with `bash`.
- `write` and `edit` return only a receipt and are never capped.

Source page: [Built-in tools](/docs/tools/).

## System prompt and codemode limits

- The root session's system prompt is assembled in this order: `base` → `<codemode>` → `append_system_prompt*` → `<project_context>` → `<cwd>`. `<project_context>` first loads the context file from the global config directory, then appends the context files of the cwd and its ancestors. `<cwd>` comes last. A subagent gets `base` + `<active_agent name="…"/>` + template body + `<codemode>` + inherited `<project_context>` and `<cwd>`, without root-only `append_system_prompt*`.
- The `<codemode>` section has one line per reachable tool, `name — short description`. MCP tools appear under the `MCP Servers` section, keyed by `mcp__<server>`.
- The codemode sandbox has a default heap cap of 64 MiB and no wall-clock limit. The interpreter honors cancellation between bytecode instructions.

Source page: [codemode sandbox](/docs/codemode/).

## Subagent and Peer concurrency, reports and limits

- `subagent_max_parallel` defaults to 20 and is one daemon-wide count. Queued and running subagent jobs count together. When the limit is full, new jobs wait in FIFO order for a slot, and the wait can be cancelled. Codemode spawn preparation follows the same rule.
- Subagent sessions cannot nest, so the effective depth is one level. The `subagent_max_depth` key was removed (OIR-175). Subagent sessions declare no `agent_*` or `peer_*` tools. When a template's `tools` list is present, entries are matched as exact tool names (the allowlist never maps aliases): naming one `job_*` tool admits only that exact tool, and unlisted tools are denied.
- When a job finishes normally, its final report is written to `oir/agent-<8hex>-report.md` in the system temp directory. The parent message has no `report:` line. The path appears only in the `path` field of the result event payload. The result JSON's `report_path` is a different file: the root session's final text for the turn, not one job's report.
- Before a child session settles its terminal report, it reclaims its live jobs, including `notify=false` ones.
- `peer_max_parallel` defaults to 10 and is independent of the subagent limit. At the cap, a new or continued `peer_prompt` errors at once instead of queueing.
- `peer_steer` returns no `fallback` when it reaches a running turn. If the job is not running, the steer is queued with `fallback: true`. The queue holds up to 64 steers.
- The peer registry holds up to 512 entries. At the cap, the least recently used idle job is evicted. When the daemon exits, every peer child process is terminated.
- Peer process output is saved at `<config dir>/transcripts/peer-<job_id>-transcript.jsonl` (falling back to `<temp_dir>/oir/` only when no config directory resolves), and harness stderr at `peer-<job_id>-stderr.log` in the same directory (private, mode `0600`). Peer `usage` is recorded separately and does not count toward the parent session's totals.
- If a peer child process dies, the session is resumed with `session/load` when the harness supports it. Otherwise the call errors and asks for a new job.
- `agent_prompt` and `peer_prompt` both accept an optional `timeout_ms`. It counts from submit or registration. On expiry the current turn is cancelled and a terminal `outcome=timeout` report is sent.
- Continuing with a `job_id` while the job is running or queued is an error; use `agent_steer` / `peer_steer` instead. Steering an idle job is also an error; prompt it to continue.
- `agent_kill` on an idle job is a no-op that succeeds. `peer_kill` cancels the current turn and keeps the session, so `peer_prompt` can continue it later. Both kill the child jobs under that job (bash, agent, peer) and drop queued steers and stale pending results. The parent receives one cancelled report.
- `workdir` on `agent_prompt` sets the child session's cwd. A relative path resolves against the parent cwd, and the directory must exist. Without it, the parent cwd is inherited. It is ignored when continuing with `job_id`. `workdir` on `peer_prompt` works the same way and sets the peer child process's cwd.
- `oir session stop <peer_job_id>` reports not running. Use `peer_kill` or `job_kill` to stop a peer.
- `peer_steer` is delivered as a second `session/prompt` on the same session, because ACP has no dedicated steer method. If the harness hands over the turn, the earlier prompt ends with `end_turn` first, and the round settles on the steer prompt's response. If the harness refuses the request because it is busy, the text is re-sent as the next prompt of the same round after the current prompt ends. When the steer reaches a running turn, the ack has no `fallback`. If the job is not running (starting, between turns, or being cancelled), the steer is queued with `fallback: true`.
- The `peer_prompt` ack is JSON with `job_id`, `peer`, and `status: "running"`. Calling `peer_kill` on an idle job returns an idempotent ack (`status: "idle"`). A missing or unknown `job_id` returns an error.
- A peer job cancelled while still starting is the exception: its queued steers surface as an error report, not a cancelled report.
- `job_status` returns the last 50 lines of output by default. `tail_lines` adjusts this, up to 1000 lines.

Source pages: [Subagents](/docs/subagents/), [Peers](/docs/peers/).

## MCP handshake and timeouts

- The handshake sends protocolVersion `2025-11-25` and accepts a server reply of `2025-11-25`, `2025-06-18`, `2025-03-26`, or an empty or missing field. Other values are errors. After initialize, it sends `notifications/initialized`.
- Initialize, tool listing, and the overall connect handshake each time out after 10 seconds. Tool calls time out after 120 seconds. All three transports behave the same.
- JSON-RPC errors come back as `JSON-RPC error <code>: <message>`. `isError` maps to the tool error flag.
- The http and sse transports need the default Cargo `tls` feature. stdio does not.
- Multiple servers connect in parallel and keep config order. The daemon caches a `Supervisor` by `(cwd, mcp_servers)`, up to 64 entries. When an entry is evicted, its live stdio children are killed. A server that failed to connect is not retried until the cache entry is invalidated.
- MCP prompts currently have only an internal query interface and no model-facing tool (partial).

Source page: [MCP](/docs/mcp/).

## Extension surfaces and roadmap

- **Subagents** are in [Subagents](/docs/subagents/).
- **Peers** are in [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/).
- **MCP** is in [MCP](/docs/mcp/).
- **Planned directions** are in the [Roadmap](/docs/roadmap/).

**skills** and **commands** (custom slash commands) are deliberately not implemented because oir is built around being lightweight and print-mode-first; neither is a TODO.
