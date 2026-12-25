---

title: Sessions and event store
description: The SQLite event-sourced store, appending and branching, -s/--session, -c/--continue, --no-save and compaction thresholds.
order: 3
section: runtime
---

# Sessions and event store

oir saves every session as an immutable tree of events in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head — events are never deleted.

## Database and tables

- The database file is `<config dir>/oir.db` under the config directory; `--no-save` uses the in-memory database `:memory:` and writes nothing to disk.
- The database includes the `sessions`, `events`, `mcp_catalog`, `blobs` and `projects` tables.
- The database runs v1–v4 migrations by `PRAGMA user_version`: v1 adds parent_session / spawn_event / agent and indexes to sessions, v2 creates `blobs`, v3 creates `projects`, and v4 adds expires_ns / cache_scope / auth_hash to mcp_catalog.

## Appending, head and paths

- Appending an event inserts a new event inside an IMMEDIATE transaction (`parent_id` points at the current head) and updates `sessions.head` atomically.
- The event path is read from leaf to root with a recursive CTE; the current head's path is read the same way.
- Moving the head accepts a full id, a prefix, or a suffix of ≥4 characters; it only moves the head and never deletes events, which is what enables rewind and branching.

## Sessions and blobs

- Session records support creating, reading, listing root sessions (root sessions only) and setting a title. Subagent sessions link to the parent Turn through the parent session, spawn event and agent fields; a fork child session can point its initial head at a parent event.
- Content blobs are deduplicated by content SHA-256 (lowercase hex) as key and can be retrieved by hash.

## Session selection

| Flag                 | Behavior                                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------ |
| `-s, --session <id>` | Resume the given session; errors with `no session <id>` if the id does not exist.                            |
| `-c, --continue`     | Continue the latest session for the current directory (by `created_ns`), or create a new one if none exists. |
| (not passed)         | Create a new session.                                                                                        |

`--no-save` cannot be combined with `-c/--continue` or `-s/--session`; both combinations error out directly (exit 2).

## Compaction threshold

- The trigger derives from the model's `contextWindow` and `maxTokens` (no longer a config key since OIR-79; the removed key is listed under [Configuration](/docs/configuration/)): reserve `maxTokens` for the output, take 75% of what remains below a 512k window and 50% at or above it, floored at min(64k, 85% of the budget) and capped at 85% of the budget. An unknown window (0) disables compaction.
- Examples: 128k window / 16,384 output → 83,712; 200k / 16,384 → 137,712; 1M / 384k → 332,288.
- The compaction result is written as a `compaction` event (with summary, keep start, mode, etc.); when messages are rebuilt later, the summary is merged with the visible history after the keep start.

For the two compaction modes see [How it works](/docs/architecture/), and for config keys see [Configuration](/docs/configuration/).
