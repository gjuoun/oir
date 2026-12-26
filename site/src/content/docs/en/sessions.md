---

title: Sessions and event store
description: SQLite event-sourced storage, append and branching, -s/--session, -c/--continue, --no-save and the compaction threshold.
order: 3
section: runtime
---

# Sessions and event store

oir stores each session as an immutable event tree in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head, never deleting events.

## Database and tables

- The database file is `oir.db` in the config directory (see [Config location and schema](/docs/config-location/) for its location and fallback); `--no-save` uses the in-memory database `:memory:` and writes nothing to disk.
- The database contains `sessions`, `events`, `mcp_catalog`, `blobs` and `projects` tables.
- Migrations run through `PRAGMA user_version` v1–v4: v1 adds parent_session / spawn_event / agent and an index to sessions, v2 creates `blobs`, v3 creates `projects`, and v4 adds expires_ns / cache_scope / auth_hash to mcp_catalog.

## Append, head and paths

- Appends are queued in memory and immediately advance the in-memory head (`parent_id` points at the current head); the background flusher writes pending batches in one `IMMEDIATE` transaction, inserting events and updating `sessions.head`, reads merge unflushed events (read-your-writes), and the Turn end forces a flush.
- Event paths are read with a recursive CTE from leaf to root; the current head path is read the same way.
- Moving the head accepts a full id, prefix or suffix of ≥4 characters and only moves the head, never deleting events, so rewind and branching are supported.

## Sessions and blobs

- Session records support create, read, list root sessions (root sessions only) and set title. Subagent sessions link to the parent Turn through the parent session, spawn event and agent fields; a fork child session can point its initial head at a parent event.
- Content blobs are deduplicated by SHA-256 (lowercase hex) as the key and can be fetched by hash.

## Session selection

| Flag                 | Behavior                                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------ |
| `-s, --session <id>` | Resume the given session (full id or prefix); errors with `no session <id>` if the id does not exist.        |
| `-c, --continue`     | Continue the latest session for the current directory (by `created_ns`), or create a new one if none exists. |
| (not passed)         | Create a new session.                                                                                        |

`--no-save` cannot be combined with `-c/--continue` or `-s/--session`; both combinations error out directly (exit 2).

## Compaction threshold

- The trigger derives from the model's `contextWindow` and `maxTokens` (no longer a config key since OIR-79; the removed key is listed under [Configuration](/docs/configuration/)): reserve `maxTokens` for the output, take 75% of what remains below a 512k window and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget; a window of 0 disables compaction (the config `contextWindow` must be a positive integer).
- Examples: 128k window / 16,384 output → 83,712; 200k / 16,384 → 137,712; 1M / 384k → 332,288.
- The compaction result is written as a `compaction` event (with summary, keep start, mode, etc.); when messages are rebuilt later, the summary is merged with the visible history after the keep start.

For the two compaction modes see [How it works](/docs/architecture/), and for config keys see [Configuration](/docs/configuration/).
