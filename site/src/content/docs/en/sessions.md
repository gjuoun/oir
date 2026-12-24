---

title: Sessions and event store
description: The SQLite event-sourced store, append/head/path, set_head, -s/--session, -c/--continue, --no-save and compaction thresholds.
order: 3
section: runtime
---

<!-- sources: docs/architecture.md crates/oir/src/kernel/store/schema.rs crates/oir/src/kernel/store/open.rs crates/oir/src/kernel/store/events.rs crates/oir/src/kernel/store/sessions.rs crates/oir/src/kernel/store/blobs.rs crates/oir/src/client/cli/args.rs crates/oir/src/kernel/config/types.rs crates/oir/src/kernel/context/tokens.rs docs/features/areas/session.ts docs/features/areas/flags.ts -->

# Sessions and event store

oir saves every session as an immutable tree of events in SQLite: Turns, tool results and compaction summaries are all appended as events, and branching only moves the head — events are never deleted.

## Database and tables

- The database file is `<config dir>/oir.db` under the config directory; `--no-save` uses the in-memory database `:memory:` and writes nothing to disk.
- `crates/oir/src/kernel/store/schema.rs` creates the tables `sessions`, `events`, `mcp_catalog`.
- `crates/oir/src/kernel/store/open.rs` runs v1–v4 migrations by `PRAGMA user_version`: v1 adds parent_session/spawn_event/agent and indexes to sessions, v2 creates `blobs`, v3 creates `projects`, v4 adds expires_ns/cache_scope/auth_hash to mcp_catalog.

## append, head and path

- `append` in `crates/oir/src/kernel/store/events.rs` inserts a new event inside an IMMEDIATE transaction (`parent_id` points at the current head) and updates `sessions.head` atomically.
- `path` walks from leaf to root with a recursive CTE to get the event path; `head_path` gets the path of the current head.
- `set_head` only moves the head (accepting a full id, a prefix, or a suffix of ≥4 characters) and never deletes events, which is what enables rewind and branching.

## Sessions and blobs

- `crates/oir/src/kernel/store/sessions.rs` provides `create_session`, `get_session`, `list_sessions` (listing only root sessions) and `set_title`. Subagent sessions link to the parent Turn through `parent_session` / `spawn_event` / `agent`; a fork child session can point its initial head at a parent event.
- `put_blob` in `crates/oir/src/kernel/store/blobs.rs` deduplicates by content SHA-256 (lowercase hex) as key; `get_blob` retrieves by hash.

## Session selection

| Flag                 | Behavior                                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------ |
| `-s, --session <id>` | Resume the given session; errors with `no session <id>` if the id does not exist.                            |
| `-c, --continue`     | Continue the latest session for the current directory (by `created_ns`), or create a new one if none exists. |
| (not passed)         | Create a new session.                                                                                        |

`--no-save` cannot be combined with `-c/--continue` or `-s/--session`; both combinations error out directly in `validate_cli_conflicts` in `crates/oir/src/client/cli/args.rs` (exit 2).

## Compaction threshold

- `compact_threshold` controls the token threshold that triggers context compaction, default 400,000 (`DEFAULT_COMPACT_THRESHOLD_TOKENS` in `crates/oir/src/kernel/context/tokens.rs`).
- The compaction result is written as a `compaction` event (with summary, `keep_from`, mode, etc.); when messages are rebuilt later, `replay_messages` renders the summary and merges it with the visible slice after `keep_from`.

For the Cached / Condensed compaction modes see [Architecture overview](/en/docs/architecture/), and for config keys see [Configuration](/en/docs/configuration/).
