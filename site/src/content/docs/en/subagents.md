---

title: Subagents
description: The agent tool, the single built-in worker type, fresh/fork, worktree, background, and parallelism/depth limits.
order: 7
section: capabilities
---

# Subagents

The `agent` tool delegates a self-contained task to a subagent: the subagent sees only the task (or, with `fork`, the parent conversation) and returns a single final report. It is not declared in the top-level tools array; it appears in the system prompt's `<codemode>` section and is called from scripts with `tools.agent(input)`.

## Call shape

The input requires `task`; optional fields are `description` (3–6 words, defaulting to the first 60 chars of the task's first line), `context` (`fresh` / `fork`), `background`, `isolation` (`none` / `worktree`) and `output_schema`. There is no `profile` / `type` field (a legacy `type` input is ignored and treated as `worker`).

- **fresh**: the child session only gets the task itself (default).
- **fork**: the child session starts from the full parent history up to the assistant turn where it was spawned; the parent session must have an assistant event.
- **background** (default `true`, OIR-94): the subagent is queued first and does not block the current step — the call returns an ack at once; at step boundaries queued tasks start by the parallel limit (FIFO), and once done the report is appended to the parent session as an `agent_report` event.
- **worktree**: creates an isolated workspace under `worktrees/<repo>/<child_id>` in the data directory with `git worktree add -q -b oir/<child_id> <path> <HEAD>`, and points the subagent's cwd at that worktree (see [Config location and schema](/docs/config-location/) for the data directory location).
- With an explicit `background: false`, a foreground subagent runs recursively in the current Turn loop and returns only its final report as the result of this `agent` call to the parent Turn.
- **Calling from codemode**: a script's `await tools.agent(input)` returns a Promise and can fan out with `Promise.all`; concurrency is bounded by `subagent_max_parallel` (FIFO queueing beyond it), and waiting on a subagent does not consume the script's wall-clock budget (there is no wall-clock limit by default; when one is set, wait time is added back to the deadline).

## Built-in worker

There is one built-in type, `worker` (custom profiles are not implemented):

| Type     | Tools                                                         | max_steps | Default context |
| -------- | ------------------------------------------------------------- | --------- | --------------- |
| `worker` | Inherits parent base + worker codemode section (no agent/MCP) | 50        | `fresh`         |

- `worker` does not spawn subagents and has no profile body of its own; its prompt is the shared base system prompt plus the worker's own `<codemode>` section (builtins minus agent, no MCP), without the root-only `<rules>` / `<project_context>` / `<cwd>`, with a JSON instruction added only when the call carries `output_schema`. The `append_system_prompt` / `append_system_prompt_file` config keys are appended to the root session's system prompt only and are never passed down to subagents (see [Configuration guide](/docs/configuration/#appending-to-the-system-prompt)).
- Parent and child both declare only `codemode` at the top level; the worker's `<codemode>` section omits agent and MCP tools; a `worktree` subagent switches its cwd to that worktree path.

## Report files

- Every finished subagent report (foreground or background) is written to `oir/agent-<8hex>-report.md` under the system temp directory; an empty report or a write failure leaves the path empty and never fails the turn.
- A background `agent_report` event payload carries a `path` field; the rendered parent message adds a `report: <path>` line right after the `[agent … · status · id …]` header (omitted when the path is empty).
- A root `-p` turn also writes its final assistant text to the same kind of file and exposes the path as `report_path` on the JSON result object; plain-text output is unchanged.

## Config and limits

- `subagents`: `on` (default) / `explicit` / `off`, also accepting booleans (true=on, false=off); `explicit` currently behaves the same as `on` (no extra restriction or hint yet); `off` forbids spawning and errors out directly.
- `subagent_max_parallel` defaults to 20, `subagent_max_depth` defaults to 1; depth is counted from root 0, and spawning is rejected once `max_depth` is reached.
- Child sessions link to the parent Turn through the parent session, spawn event and agent fields; a direct `agent` call also records `agent_spawn` / `agent_report` events, while inner codemode script calls do not write an outer `agent_spawn` (see [Sessions and event store](/docs/sessions/)).
