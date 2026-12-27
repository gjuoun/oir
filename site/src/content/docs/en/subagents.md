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

- **agent_prompt (no job_id → new)**: starts a new subagent job. `fresh` gives the job only the task (default); `fork` starts the job from the full parent (main agent session) history up to the assistant turn where it was spawned, which requires a parent assistant event. Jobs always run in the background (OIR-94; there is no foreground mode and no `background` parameter): the job is queued first, the call returns an ack carrying the job_id at once, `drain_background` runs queued jobs sequentially in FIFO order at step boundaries (at most `subagent_max_parallel` per drain), and the report arrives as an `agent_report` event in a later parent message. From codemode, `await tools.agent_prompt(input)` returns a Promise that can fan out with `Promise.all`; each call resolves with its job's ack.
- **agent_prompt (with job_id → continue)**: once the job has finished, the same subagent job session is **continued** for another round with its context kept (`preset` / `context` ignored; if the original template file was removed, it falls back to an empty-description/empty-prompt `fresh` template). If the job is still running or queued, `agent_prompt` errors and points at `agent_steer`. An unknown job, or one that is not this session's job, errors with `unknown job "…"` (prefixed with `error: ` inside codemode scripts; unambiguous prefixes also match).
- **agent_steer (with job_id)**: while the job is running or queued, `task` is **steered** in at the next step boundary (a queued job records it as a steer event on its session, seen when it starts). On a finished (idle) job it errors and points at `agent_prompt`; a missing `job_id` or `task` errors too.
- **agent_kill (with job_id)**: terminates the job's running turn; the report `status` is `cancelled` (a queued job is dequeued and reported cancelled the same way). An already-idle job returns idempotently (already idle), and the job can be continued afterwards with `agent_prompt`. An unknown job errors the same way (`unknown job "…"`, prefixed with `error: ` in codemode).

Acks and `agent_spawn` / `agent_report` payloads carry the `job_id` for later `agent_prompt` / `agent_steer` / `agent_kill` calls; the payloads' `description` fields hold the preset's template description (or empty). Job ids share the root session id format: `s_` + 6 base36 random chars (8 chars, collision-checked against the store at generation).

## Templates

A subagent's type is decided by a **template**: a markdown file with frontmatter (opencode style):

- Locations: global `<config dir>/agents/*.md` and project `<cwd>/.oir/agents/*.md` (see [Config location and schema](/docs/config-location/) for the config directory; `.md` matching is case-insensitive); a project template overrides a same-named global one (including the built-in `worker`).
- The template name is the file stem without `.md`; the file body is that subagent's system prompt, appended after the base prompt inherited from the parent session.
- Frontmatter fields (parsed line by line as `key: value`, keys lowercased and matching outer quotes stripped — not full YAML; unknown keys ignored): `description` (required, one line, shown in the tool description list), `model` (optional, defaults to the parent session's model), `effort` (optional, defaults to the current turn's effort), `context` (`fresh` / `fork`, default `fresh`). A legacy `background` frontmatter key is ignored (jobs always run in the background); the `context` default applies only when the call does not set it explicitly.
- Files that fail to parse (missing description, invalid context, unreadable) are skipped without affecting other templates or the turn.

Example (`.oir/agents/finder.md`):

    ---
    description: Search-only subagent that reports evidence and edits nothing
    effort: low
    ---
    You only search and report evidence (paths, line numbers, command output); never edit any file.

## Built-in worker, cannot be disabled

- A built-in `worker` template is provided by default (read-only research worker soul: `Read first:` step 0 reads the named skill, never edits code or project files, writes only the report and returns its path plus a 1–2 sentence summary; inherits the parent base and tools, never spawns further). Subagent jobs unconditionally forbid nested spawns (`TurnSetup::worker` hardcodes `can_spawn: false` and an empty template list). The built-in worker is always available and cannot be turned off via config (see the [Configuration guide](/docs/configuration/)); a same-named file template (e.g. `agents/worker.md`) overrides it.
- When the current turn may not spawn a new job (e.g. `subagent_max_depth: 0`) or no templates exist, all three agent tools are omitted from the codemode reachable set, its declared types, and the prompt's `<codemode>` section; in validation, only new spawns require `can_spawn`, so `continue`/`steer`/`kill` with a `job_id` ignore depth if invoked directly.

## Report files

- Every normally finished subagent job with a non-empty report writes its final report to `oir/agent-<8hex>-report.md` under the system temp directory; an empty report, error or write failure leaves `path` empty and never fails the turn. Killed jobs: queued kills, parent-cancelled queued jobs, and running kills with no assistant text report a cancellation note and write **no file** (`path: ""`); a running kill that already emitted assistant text writes and reports that existing text (not the cancellation note).
- A background `agent_report` event payload carries a `path` field; the rendered parent message adds a `report: <path>` line right after the `[subagent job <preset> · <status> · job_id <job_id>]` header (omitted when the path is empty).
- A root turn ending in any non-text format (`json` / `stream-json`, including errors or cancellations with non-empty accumulated text) writes its final assistant text to the same kind of file and exposes the path as `report_path`; plain-text output is unchanged and skips the report file.

## Config and limits

- `subagents`: `on` (default) / `explicit` (case-sensitive), also accepting boolean `true`=`on`; `false` or `"off"` is a config error (`subagents cannot be disabled: the worker subagent is always available`); `explicit` adds no hard restriction, but appends `" Only use this tool when the user explicitly asks for subagents or delegation."` to `agent_prompt`'s description.
- The built-in `worker` template is always present and cannot be disabled; a same-named file template overrides it.
- `subagent_max_parallel` defaults to 20 (direct kernel `Limits::default()` is 6) and `subagent_max_depth` to 1; depth is counted from root 0, and because subagents are hardcoded non-spawning, only `0` (disables new spawns) vs `≥ 1` (allows root spawns) changes behavior (`continue` with `job_id`, `agent_steer` and `agent_kill` allocate no new session and ignore depth).
- Job sessions link to the main agent's session through `parent_session`, `spawn_event` and the `agent` column (`sessions` table column and `SessionInfo` field are `agent`, while event payloads use `preset`; both store the template name); a direct `agent_prompt` call records `agent_spawn` / `agent_report` events, while inner codemode script calls omit the outer `agent_spawn` (still writing `agent_report`; see [Sessions and event store](/docs/sessions/)).
