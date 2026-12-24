---

title: Architecture overview
description: An overview of the three layers, the Turn state machine, codemode and context compaction, permissions and gates.
order: 2
section: runtime
---

# Architecture

This page is condensed from `docs/architecture.md` at the repo root and describes the current code structure of `crates/oir/src`.

## Three layers and dependency direction

| Layer  | Path                    | Responsibility                                                                                                         |
| ------ | ----------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| client | `crates/oir/src/client` | CLI argument parsing, loading config and skills/commands, driving a headless Turn, rendering output.                   |
| kernel | `crates/oir/src/kernel` | Turn state machine, config, event store, model calls, tool dispatch, permission gate, hooks, MCP, codemode, subagents. |
| tools  | `crates/oir/src/tools`  | Built-in tool implementations and registry: read/write/edit/bash, background process, output truncation.               |

The dependency direction is `client` → `kernel` → `tools`. `crates/oir/src/kernel` and `crates/oir/src/tools` must not reference `crate::client`, enforced by the boundary stage of `scripts/check.sh`; the three layers interact through plain data types such as `ToolCtx`, `ToolOutput` and `ToolClass`.

## kernel modules

| Module    | Path                               | Responsibility                                                                                                |
| --------- | ---------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| agent     | `crates/oir/src/kernel/agent`      | Rebuilds canonical messages, the system prompt and tool defs from the head path.                              |
| catalog   | `crates/oir/src/kernel/catalog.rs` | Model id → `ModelSpec` (`WireApi`, `base_url`, `secret_name`).                                                |
| codemode  | `crates/oir/src/kernel/codemode`   | rquickjs sandbox; a new Runtime/Context per call, 64 MiB heap and 60 s wall clock by default.                 |
| context   | `crates/oir/src/kernel/context`    | Token estimation and compaction decisions (visible / minimal_cut / choose_cut / keep_budget).                 |
| dispatch  | `crates/oir/src/kernel/dispatch`   | Tool dispatch: parse → before_tool hooks → gate → execute → after_tool hooks.                                 |
| gate      | `crates/oir/src/kernel/gate`       | The single permission decision point; hard limits → rules deny > ask > allow → permission mode.               |
| hooks     | `crates/oir/src/kernel/hooks`      | Six lifecycle events and merging of plugin/shell hook answers.                                                |
| llm       | `crates/oir/src/kernel/llm`        | Model streaming request supervisor; `RetryPolicy` up to 8 attempts, retrying only before any output delta.    |
| mcp       | `crates/oir/src/kernel/mcp`        | MCP client: stdio/HTTP transport, startup catalog snapshot, tools/resources/prompts.                          |
| rules     | `crates/oir/src/kernel/rules`      | allow/ask/deny rule parsing and matching (shell compound commands per segment, path globs, web_fetch domain). |
| scope     | `crates/oir/src/kernel/scope.rs`   | `CancellationToken` wrapper; parent cancellation propagates to all child tasks.                               |
| secrets   | `crates/oir/src/kernel/secrets.rs` | Credential lookup: macOS keychain (service `oi`) → 0600 `secrets.json` fallback.                              |
| skills    | `crates/oir/src/kernel/skills`     | `SKILL.md` registry and slash expansion.                                                                      |
| store     | `crates/oir/src/kernel/store`      | SQLite event-sourcing tree: append, path, head_path, set_head, blob.                                          |
| subagent  | `crates/oir/src/kernel/subagent`   | Subagent profiles and spawn preparation (fresh/fork, worktree, background).                                   |
| transport | `crates/oir/src/kernel/transport`  | reqwest streaming POST and incremental SSE parsing.                                                           |
| turn      | `crates/oir/src/kernel/turn`       | Turn state machine entry `run_turn` and its sub-steps.                                                        |
| wire      | `crates/oir/src/kernel/wire`       | Four wire adapters: anthropic, completions, responses, gemini.                                                |

## Turn state machine

Every Turn enters `loop_impl` from `crates/oir/src/kernel/turn/entry.rs` and advances serially on the current thread, executing tool calls one by one in the order the model gave them:

1. **Write the user event**: when a prompt is passed, append a `user` event at head; a fork subagent can reuse seeded history.
2. **pre-hooks**: the first entry triggers `session_start`; every prompt triggers `user_prompt`, where `block` rewinds head and ends the Turn; `context` is injected as a context event.
3. **step loop** (default cap `max_steps = 200`):
   - drain background work: run queued background subagents by `max_parallel`, collect finished background shell jobs.
   - in-step compaction and model stream: estimate tokens, run Cached compaction when `compact_threshold` is reached; on a request overflow retry with Condensed compaction, at most 2 times.
   - write the result as an `assistant` event and record usage.
   - on `max_tokens` cutoff, unfinished tool_use calls are written as "not executed" error results; 3 consecutive cutoffs end the Turn with `max_tokens`, otherwise a continuation prompt is injected for the next step.
   - with no tool_calls, run stop hooks (consecutive cap 8); without `continue`, drain background work, emit `TurnEnd` and finish.
   - with tool_calls, execute each and write `tool_result`: `agent` recursively runs a subagent; `codemode` passes the Meta gate on the outside and then gates every inner call individually; MCP tools go through `mcp__<server>__<tool>`; everything else goes through `dispatch/tool_use.rs`.
4. **max_steps exhausted**: drain background work, fire the `turn_end` notification, and end with `max_steps`.

Cancellation uniformly uses `CancellationToken`; it is checked at step start, while waiting for/reading the model stream, and before tool execution.

## Persistence layer: store

`crates/oir/src/kernel/store` keeps the event-sourced session tree in SQLite (the database is `<config dir>/oir.db`, `--no-save` uses `:memory:`): `append` atomically moves head, `set_head` only moves head without deleting events, blobs are deduplicated by SHA-256. See [Sessions and event store](/en/docs/sessions/).

## Model layer

`crates/oir/src/kernel/catalog.rs` picks one of the four wire APIs from the model id, `crates/oir/src/kernel/secrets.rs` looks up credentials (macOS keychain → 0600 `secrets.json`), and `crates/oir/src/kernel/llm` handles streaming requests and retries. See [Models and providers](/en/docs/models/).

## codemode and compact

- **codemode**: rquickjs creates a new Runtime/Context per call; the JS prelude exposes `console`, `text(v)`, `ALL_TOOLS` and the `tools` proxy; default heap 64 MiB, wall clock 60 s; the outer call passes the Meta gate and every inner call passes the gate again.
- **compact**: the threshold defaults to 400,000 tokens (overridable via `compact_threshold`), estimated against the most recent assistant usage as anchor. Cached mode reuses system/tools/history and appends a compaction instruction (summary budget 32,000 tokens); Condensed mode builds a trimmed plain-text transcript on overflow. The summary is written as a `compaction` event; `replay_messages` renders `<conversation-summary>` merged with the visible slice; the keep budget takes the minimum of `KEEP_TOKENS` (20,000), threshold/8 and estimate/4.

## Permission gate, rules and hooks

- **gate**: applies hard limits first (read-only rejects writes/shell/MCP; protected sensitive directories are rejected; normalized paths prevent escapes), then deny > ask > allow rules override the permission mode. Writes are constrained by `write_roots` (default cwd) by default; Ask mode auto-allows reads, while writes/shell/MCP need to ask; Yolo allows everything but hard limits and deny rules still apply. Headless has no prompter/reviewer, so Ask and Review return an error tool_result.
- **rules**: rules are written `tool` or `tool(spec)`; shell compound commands are split into segments and command substitution/redirection is never allowed through allow; paths use globset matching; web_fetch supports `domain:host`.
- **hooks**: the six events (session_start / user_prompt / before_tool / after_tool / stop / notification) receive a stdin JSON payload plus environment-variable context; exit 0 is success, exit 2 blocks/continues; answers can contain context, block/deny, input, content, append, continue.

## Lints and gates

- The root `Cargo.toml` workspace lints: `unsafe_code = "deny"`; clippy sets `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro` and friends to deny, with `pedantic` as warn; test builds relax some lints.
- `scripts/check.sh` runs fmt / clippy / test / check / features / lines300 / boundary in order; each stage prints `ok` or `FAIL`, and all passing prints `gate ok`.
