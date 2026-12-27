---

title: Subagents
description: The agent_prompt / agent_steer / agent_kill tools, preset templates (built-in worker and agents/*.md), and parallelism/depth limits.
order: 4
section: capabilities
---

# Subagents

Three tools delegate work to subagents (subagent jobs): `agent_prompt` starts or continues a job, `agent_steer` sends instructions to a running job, and `agent_kill` cancels a job's current turn. Like local tools, they are called from a codemode script as `tools.agent_prompt({...})`.

## The three tools

| Tool           | Fields                                                                                                                       | What it does                                                                                          |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `agent_prompt` | `task` (required), `job_id` (optional), `preset` (optional, default `worker`), `context` (`fresh` / `fork`, default `fresh`) | Without `job_id`: start a new job. With `job_id`: run another round on a finished job (context kept). |
| `agent_steer`  | `task`, `job_id` (both required)                                                                                             | Add instructions to a running or queued job.                                                          |
| `agent_kill`   | `job_id` (required)                                                                                                          | Cancel the job's current turn; it can still be continued with `agent_prompt`.                         |

- A new job always runs in the background: the call returns an ack with a `job_id` immediately, and the report arrives as a message in the parent session when the job finishes. Use `Promise.all` to launch several at once.
- `context: fresh` (default) gives the subagent only the task; `fork` also carries the parent conversation up to the spawn point.
- Continuing a running or queued job with `job_id` errors — use `agent_steer` instead.
- A subagent inherits the parent's MCP tools (`mcp__*`), `<cwd>` and `<project_context>` (`AGENTS.md`, etc.), but not the root-only appended system prompt; its system prompt carries an `<active_agent name="<preset>"/>` tag.

## Preset templates

A job's behaviour comes from its **preset** (template): a markdown file with frontmatter. The file name without `.md` is the preset name and the body is the subagent's system prompt.

- Locations: global `<config dir>/agents/*.md` and project `<cwd>/.oir/agents/*.md` (a project template overrides a same-named global one, including the built-in `worker`).
- Frontmatter: `description` (required, one line, listed under `agent_prompt`'s available presets), `model` (optional, defaults to the parent session), `effort` (optional, defaults to the parent turn), `context` (`fresh` / `fork`, default `fresh`), `tools` (optional inner-tool allowlist, e.g. `[codemode, read, bash]`; builtin tool names or `mcp__<server>__<tool>` names; omitted means unrestricted; enforced both when listing tools and at execution).

Example (`.oir/agents/finder.md`):

    ---
    description: Finds evidence only; never edits files
    effort: low
    ---
    Search and report evidence only (paths, line numbers, command output); do not edit any file.

## Built-in worker

A built-in preset `worker` is always available: a neutral, general-purpose worker that inherits the main agent's tools and permissions and completes the delegated task in an isolated context (follow the task instructions, work autonomously with the tools, end with a concise report). It cannot be disabled by configuration; a same-named file template can override it.

## Limits and reports

- `subagent_max_parallel` defaults to 20 (queued background jobs in a batch run concurrently up to that limit) and `subagent_max_depth` to 1; a subagent cannot spawn another subagent (depth only matters for the root session: `0` disables spawning).
- When a job finishes normally, its final report is written to `oir/agent-<hex>-report.md` in the temp dir and the parent message header carries `report: <path>`; the root session also reports it as `report_path` in `json` / `stream-json` results.
