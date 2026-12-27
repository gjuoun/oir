---

title: Sessions and event store
description: SQLite event-sourced storage, append and branching, session subcommands, steer/queue/stop and the compaction threshold.
order: 3
section: runtime
---

# Sessions and event store

oir stores each session as an immutable event tree in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head, never deleting events.

## Database and tables

- The database file is `oir.db` in the config directory (see [Config location and schema](/docs/config-location/) for its location and fallback).
- The database contains `sessions`, `events`, `mcp_catalog`, `blobs` and `projects` tables.
- Migrations run through `PRAGMA user_version` v1–v5: v1 adds parent_session / spawn_event / agent and an index to sessions, v2 creates `blobs`, v3 creates `projects`, v4 adds expires_ns / cache_scope / auth_hash to mcp_catalog, and v5 creates the `idx_sessions_cwd_created` index for the latest-session-per-cwd lookup.

## Append, head and paths

- Appends are queued in memory and immediately advance the in-memory head (`parent_id` points at the current head); the background flusher writes pending batches in one `IMMEDIATE` transaction, inserting events and updating `sessions.head`, reads merge unflushed events (read-your-writes), and the Turn end forces a flush.
- Event paths are read with a recursive CTE from leaf to root; the current head path is read the same way.
- An `assistant` event payload carries the content blocks, `stop_reason` and `usage` (persisting only `input_tokens` / `output_tokens`, without `cache_read_tokens` / `cache_write_tokens`); self-instrumented `ttft_ms` (request sent → first content/thinking delta) and `decode_ms` (first delta → stream end, milliseconds) are recorded only when a text or thinking delta is emitted, so tool-call-only steps and older data lack these two fields.
- Moving the head accepts a full id, prefix or suffix (real event ids are `e_` + 24 hex chars, 26 chars total); any non-empty input must be ≥4 characters (checked before lookup), while `""` clears `sessions.head` to `NULL`. It only moves the head, never deleting events, so rewind and branching are supported.

## Sessions and blobs

- Session records support create, read, list root sessions (root sessions only, newest `created_ns` first) and set title. New sessions (root and subagent share one generator) get an `s_` + 6 base36-char random id (8 chars), re-rolled on a store collision; ids are no longer time-ordered, ordering uses `created_ns`. Imported sessions may keep a specified id. Subagent sessions link to the parent Turn through the parent session, spawn event and agent fields; a fork child session can point its initial head at a parent event.
- Content blobs are deduplicated by SHA-256 (lowercase hex) as the key and can be fetched by hash.

## Session selection and control

| Command                                | Behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir session new [PROMPT]`             | Creates a new session (optionally with `--session <id>`); with PROMPT runs the first turn, otherwise prints the id.                                                                                                                                                                                                                                                                                                                                                                                   |
| `oir session continue [<id>] [PROMPT]` | Resumes the given session (full id or prefix), or the latest session for the current directory when id is omitted (creating a new one if none exists); a single positional arg matching no session (or `-`) is treated as the prompt (`-` reads stdin); without PROMPT prints the resolved id.                                                                                                                                                                                                        |
| `oir session list`                     | One line per session (capped at 1,000 rows): id, `running` / `idle`, created/updated, title (or cwd).                                                                                                                                                                                                                                                                                                                                                                                                 |
| `oir session show <id>`                | Key/value block: id, title, cwd, created/updated, events, state, last stop_reason, model, usage totals, cost, stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Note: persisted `assistant` events store only `input_tokens`/`output_tokens` (and `compaction` events are skipped), so `cache_read` and `cache_write` are always `0` and cost excludes cache tokens; full cache usage and cost appear in the `json`/`stream-json` result. |
| `oir session steer <id> <text...>`     | Injects a user message into the running turn at the next step boundary; on an idle session behaves like `queue`.                                                                                                                                                                                                                                                                                                                                                                                      |
| `oir session queue <id> <text...>`     | Delivers the message after the current turn ends and starts a new turn.                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `oir session stop <id>`                | Cancels the running turn and clears pending `steer`/`queue` (`stop` itself prints `stopped <id>` and exits 0, or 1 if idle); the cancelled Run process ends with `stop_reason: cancelled` and exit 130; the session stays resumable.                                                                                                                                                                                                                                                                  |

A Run for a session that already has a running turn returns an error. After a turn ends, non-empty queued messages start the next turn on the same connection; steer events are persisted as `steer` events and rendered to the model as user messages.

## Compaction threshold

- The trigger derives from the model's `contextWindow` and the effective output cap (`max_tokens` when non-zero, else the model's `maxTokens`; no longer a config key since OIR-79; the removed key is listed under [Configuration](/docs/configuration/)): reserve that output cap (falling back to the full window if the cap ≥ window), take 75% of what remains below a 512k window (decimal `512_000`) and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; a window of 0 disables compaction (the config `contextWindow` must be a positive integer).
- Examples: 128,000 window / 16,384 output → 83,712; 200,000 / 16,384 → 137,712; 1,048,576 (1 MiB) / 384,000 → 332,288 (decimal 1,000,000 / 384,000 → 308,000).
- The compaction result is written as a `compaction` event (with summary, keep start, mode, etc.); when messages are rebuilt later, the summary is merged with the visible history after the keep start.

For the two compaction modes see [How it works](/docs/architecture/), and for config keys see [Configuration](/docs/configuration/).
