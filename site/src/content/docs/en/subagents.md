---

title: Subagents
description: The agent tool, the single built-in worker type, fresh/fork, worktree, background, and parallelism/depth limits.
order: 7
section: capabilities
---

# Subagents

The `agent` tool delegates a self-contained task to a subagent: the subagent sees only the task (or, with `fork`, the parent conversation) and returns a single final report.

## Call shape

The input requires `task`; `context` (`fresh` / `fork`), `background`, `isolation` (`none` / `worktree`) and `output_schema` are optional. There is no `profile` / `type` field (a legacy `type` input is ignored and treated as `worker`).

- **fresh**: the child session only gets the task itself (default).
- **fork**: the child session starts from the full parent history up to the assistant turn where it was spawned; the parent session must have an assistant event.
- **background**: the subagent is queued first and does not block the current step; at step boundaries queued tasks start by the parallel limit (FIFO), and once done the report is appended to the parent session as an `agent_report` event.
- **worktree**: creates an isolated workspace under `<data dir>/worktrees/<repo>/<child_id>` with `git worktree add -q -b oir/<child_id> <path> <HEAD>`, and points the subagent's cwd at that worktree.
- A foreground subagent runs recursively in the current Turn loop and returns only its final report as the result of this `agent` call to the parent Turn.
- **Calling from codemode**: a script's `await tools.agent(input)` returns a Promise and can fan out with `Promise.all`; concurrency is bounded by `subagent_max_parallel` (FIFO queueing beyond it), and waiting on a subagent pauses the script's 60-second budget.

## Built-in worker

There is one built-in type, `worker` (custom profiles are not implemented):

| Type     | Tools and permissions                             | max_steps | Default context |
| -------- | ------------------------------------------------- | --------- | --------------- |
| `worker` | Inherits the parent agent's tools and permissions | 50        | `fresh`         |

- `worker` does not spawn subagents and has no profile body of its own; its prompt is the shared base system prompt (including skills), with a JSON instruction added only when the call carries `output_schema`. The `append_system_prompt` / `append_system_prompt_file` config keys are appended to the root session's system prompt only and are never passed down to subagents (see [Configuration guide](/docs/configuration/#appending-to-the-system-prompt)).
- Child sessions inherit the parent Turn's permission gate (mode, rules and write roots); a `worktree` subagent adds that worktree path to its write roots and switches its cwd.

## Config and limits

- `subagents`: `on` (default) / `explicit` (only delegate when the user explicitly asks; the tool description gets an added hint) / `off` (spawning is forbidden and errors out directly).
- `subagent_max_parallel` defaults to 20, `subagent_max_depth` defaults to 1; depth is counted from root 0, and spawning is rejected once `max_depth` is reached.
- Child sessions link to the parent Turn through the parent session, spawn event and agent fields (see [Sessions and event store](/docs/sessions/)).
