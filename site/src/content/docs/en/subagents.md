---
title: Subagents
description: The agent_prompt/agent_steer/agent_kill tools, templates (built-in worker + agents/*.md), new/steer/continue/kill, fresh/fork, background, and parallelism/depth limits.
order: 7
section: capabilities
---

# Subagents

Three flat tools delegate to subagents: `agent_prompt` starts or continues a subagent job, `agent_steer` sends instructions to a running/queued job, and `agent_kill` cancels a job's current turn. A spawned subagent sees only the task (or, with `fork`, the parent conversation) and returns a single final report. They are not declared in the top-level tools array; they appear in the system prompt's `<codemode>` section and are called from scripts with `tools.agent_prompt(input)` (etc.). The `agent_prompt` description (also rendered as JSDoc in the system prompt's types block) lists every available preset — the built-in `worker` plus `agents/*.md` templates — as name + description, like opencode's Task tool.

## Call shape: three flat tools

`agent_prompt` fields: `task` (required), `job_id` (optional), `preset` (template name; omitted = `worker`, otherwise the template file stem without `.md`; only honored for a new job, ignored when `job_id` is given), and `context` (`fresh` / `fork`; new jobs only). `agent_steer` fields: `task` + `job_id` (both required). `agent_kill` fields: `job_id` (required). There are no `background` or `description` parameters: jobs always run in the background. Terminology: a **session** is the main agent; a **job** is a subagent job (background job / ACP job), and its id is always called `job_id`. There is no `profile` field; a legacy `type` input is ignored, and `preset` matches template names exactly. The old single `agent` tool name survives only as a parse alias (its `action` field decides the verb); it appears in no schema.

- **agent_prompt (no job_id → new)**: starts a new subagent job. `fresh` gives the job only the task (default); `fork` starts the job from the full parent (main agent session) history up to the assistant turn where it was spawned, which requires a parent assistant event. Jobs always run in the background (OIR-94; there is no foreground mode and no `background` parameter): the job is queued first, the call returns an ack carrying the job_id at once, queued jobs start at step boundaries under the parallel limit (FIFO), and the report arrives as an `agent_report` event in a later parent message. From codemode, `await tools.agent_prompt(input)` returns a Promise that can fan out with `Promise.all`; each call resolves with its job's ack.
- **agent_prompt (with job_id → continue)**: once the job has finished, the same subagent job session is **continued** for another round with its context kept (`preset` / `context` ignored). If the job is still running or queued, `agent_prompt` errors and points at `agent_steer`. An unknown job, or one that is not this session's job, errors with `error: unknown job "…"`.
- **agent_steer (with job_id)**: while the job is running or queued, `task` is **steered** in at the next step boundary (a queued job records it as a steer event on its session, seen when it starts). On a finished (idle) job it errors and points at `agent_prompt`; a missing `job_id` or `task` errors too.
- **agent_kill (with job_id)**: terminates the job's running turn; the report `status` is `cancelled` (a queued job is dequeued and reported cancelled the same way). An already-idle job returns idempotently (already idle), and the job can be continued afterwards with `agent_prompt`. An unknown job errors the same way.

Acks and `agent_spawn` / `agent_report` payloads carry the `job_id` for later `agent_prompt` / `agent_steer` / `agent_kill` calls; the payloads' `description` fields hold the preset's template description (or empty). Job ids share the root session id format: `s_` + 6 base36 random chars (8 chars, collision-checked against the store at generation).

## Templates

A subagent's type is decided by a **template**: a markdown file with frontmatter (opencode style):

- Locations: global `<config dir>/agents/*.md` (the config dir is `OIR_CONFIG_DIR`, else `$XDG_CONFIG_HOME/oir` or `~/.config/oir`) and project `<cwd>/.oir/agents/*.md`; a project template overrides a same-named global one (including the built-in `worker`).
- The template name is the file stem without `.md`; the file body is that subagent's system prompt, appended after the base prompt inherited from the parent session.
- Frontmatter fields: `description` (required, one line, shown in the tool description list), `model` (optional, defaults to the parent session's model), `effort` (optional, defaults to the current turn's effort), `context` (`fresh` / `fork`, default `fresh`). A legacy `background` frontmatter key is ignored (jobs always run in the background); the `context` default applies only when the call does not set it explicitly.
- Files that fail to parse (missing description, invalid context, unreadable) are skipped without affecting other templates or the turn.

Example (`.oir/agents/finder.md`):

    ---
    description: Search-only subagent that reports evidence and edits nothing
    effort: low
    ---
    You only search and report evidence (paths, line numbers, command output); never edit any file.

## Built-in worker, cannot be disabled

- A built-in `worker` template is provided by default (its body is the pi-headless worker soul: first read the skill named in the prompt, then follow it; inherit the parent base and tools, do only the assigned task, never spawn further). Subagents do not spawn subagents. The built-in worker is always available and cannot be turned off via config (see the [Configuration guide](/docs/configuration/)); a same-named file template (e.g. `agents/worker.md`) overrides it.
- The old built-in `general` / `explore` types are gone: they are not in the template registry, the preset list, or any agent tool schema; a legacy `type: "general"` / `type: "explore"` input is ignored and falls back to the default `worker` (`preset` still matches template names exactly).
- The three agent tools appear only when the current turn may spawn a new job; at the depth limit they are omitted from the codemode reachable set, its declared types, and the prompt's `<codemode>` section.

## Report files

- Every finished subagent job report (finished or killed) is written to `oir/agent-<8hex>-report.md` under the system temp directory; an empty report or a write failure leaves the path empty and never fails the turn. A killed job's report body is the cancellation note.
- A background `agent_report` event payload carries a `path` field; the rendered parent message adds a `report: <path>` line right after the `[subagent job … · status · job_id …]` header (omitted when the path is empty).
- A root `-p` turn writes its final assistant text to the same kind of file for JSON/stream-json results and exposes the path as `report_path`; plain-text output is unchanged and skips the report file.

## Config and limits

- `subagents`: `on` (default) / `explicit`, also accepting boolean true=on; `false` or `"off"` is a config error (`subagents cannot be disabled: the worker subagent is always available`); `explicit` currently behaves the same as `on`.
- The built-in `worker` template is always present and cannot be disabled; a same-named file template overrides it.
- `subagent_max_parallel` defaults to 20 and `subagent_max_depth` to 1; depth is counted from root 0 and new jobs are rejected once `max_depth` is reached (prompt-with-job_id continue, steer and kill allocate no new session and ignore depth).
- Job sessions link to the main agent's session through the parent session, spawn event and preset fields (the preset field is the template name); a direct `agent_prompt` call also records `agent_spawn` / `agent_report` events, while inner codemode script calls do not write an outer `agent_spawn` (see [Sessions and event store](/docs/sessions/)).
