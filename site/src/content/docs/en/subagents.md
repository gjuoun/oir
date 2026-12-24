---

title: Subagents
description: The agent tool, general/explore profiles, fresh/fork, worktree, background, and parallelism/depth limits.
order: 7
section: capabilities
---

# Subagents

The `agent` tool delegates a self-contained task to a subagent: the subagent sees only the task (or, with `fork`, the parent conversation) and returns a single final report.

## Call shape

`crates/oir/src/kernel/subagent/payload.rs` defines the input: `task` is required; `profile`, `context` (`fresh` / `fork`), `background`, `isolation` (`none` / `worktree`) and `output_schema` are optional.

- **fresh**: the child session only gets the task itself (default).
- **fork**: the child session starts from the full parent history up to the assistant turn where it was spawned; the parent session must have an assistant event.
- **background**: the subagent is queued first and does not block the current step; `drain_background` at step boundaries starts queued tasks by `max_parallel` (FIFO), and once done the report is appended to the parent session as an `agent_report` event.
- **worktree**: creates an isolated workspace under `<data dir>/worktrees/<repo>/<child_id>` with `git worktree add -q -b oir/<child_id> <path> <HEAD>`, and points the subagent's cwd at that worktree.
- A foreground subagent runs recursively in the current Turn loop and returns only its final report as the result of this `agent` call to the parent Turn.

## Built-in profiles

The current code registers only two built-in profiles (`crates/oir/src/kernel/subagent/profile.rs`, `source: "builtin"`; custom frontmatter profiles are not implemented):

| profile   | Tools and permissions                                         | max_steps | Default context |
| --------- | ------------------------------------------------------------- | --------- | --------------- |
| `general` | Inherits the parent agent's tools and permissions             | 50        | `fresh`         |
| `explore` | Only `read` / `bash`, permission mode readonly, `effort: low` | 40        | `fresh`         |

## Config and limits

- `subagents`: `on` (default) / `explicit` (only delegate when the user explicitly asks; the tool description gets an added hint) / `off` (spawning is forbidden and errors out directly).
- `subagent_max_parallel` defaults to 6, `subagent_max_depth` defaults to 1 (`crates/oir/src/kernel/subagent/limits.rs`); depth is counted from root 0, and spawning is rejected once `max_depth` is reached.
- Child sessions link to the parent Turn through the `parent_session` / `spawn_event` / `agent` fields (see [Sessions and event store](/en/docs/sessions/)); spawning and reaping live in `crates/oir/src/kernel/turn/subagent.rs`.
