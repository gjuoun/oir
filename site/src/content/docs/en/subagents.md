---
title: Subagents
description: The agent tool, templates (built-in general + agents/*.md), prompt/kill (new, steer, continue), fresh/fork, background, and parallelism/depth limits.
order: 7
section: capabilities
---

# Subagents

The `agent` tool delegates a self-contained task to a subagent: the subagent sees only the task (or, with `fork`, the parent conversation) and returns a single final report. It is not declared in the top-level tools array; it appears in the system prompt's `<codemode>` section and is called from scripts with `tools.agent(input)`. The tool description lists the currently available templates (name — description), like opencode's Task tool.

## Call shape: two verbs, prompt and kill

The `action` input is `prompt` (default) / `kill`. The parser also accepts `run` / `steer` / `resume` / `continue` / `start` as aliases for prompt and `stop` / `cancel` as aliases for kill, but the schema and the tool description list only `prompt` / `kill`. Fields: `task`, `description` (3–6 words, defaulting to the first 60 chars of the task's first line), `subagent` (template name, default `general`; only honored when starting a new child, ignored when `child` is given), `child` (an existing child's id; aliases `session_id` / `child_id` / `job_id`), `context` (`fresh` / `fork`; new children only), and `background`. There is no `profile` field; a legacy `type` input is ignored, and `subagent: "worker"` resolves to the built-in `general` template.

- **prompt (no child → new)**: starts a new child (the existing behavior). `fresh` gives the child only the task (default); `fork` starts the child from the full parent history up to the assistant turn where it was spawned, which requires a parent assistant event. `background` (default `true`, OIR-94): the subagent is queued first, the call returns an ack carrying the child id at once, queued tasks start at step boundaries under the parallel limit (FIFO), and the report arrives as an `agent_report` event; pass `background: false` to wait for the report inside the call. From codemode, `await tools.agent(input)` returns a Promise that can fan out with `Promise.all`, and waiting does not consume the script's wall-clock budget.
- **prompt (with child → steer / continue)**: while the child is running or queued, the text is **steered** in at the next step boundary (a queued child records it as a steer event on its session, seen when it starts); once the child has finished, the same child session is **continued** for another round with its context kept (`subagent` / `context` ignored). An unknown child, or one that is not this session's child, errors with `error: unknown child "…"`.
- **kill (with child)**: terminates the child's running turn; the report `status` is `cancelled` (a queued child is dequeued and reported cancelled the same way). An already-idle child returns idempotently (already idle), and the child can be prompted again afterwards. An unknown child errors the same way.

Acks and `agent_spawn` / `agent_report` payloads carry the child id (the payload field `child`; in reports the same value as the existing `agent_id`) for later prompt / kill calls. Child ids share the root session id format: `s_` + 6 base36 random chars (8 chars, collision-checked against the store at generation).

## Templates

A subagent's type is decided by a **template**: a markdown file with frontmatter (opencode style):

- Locations: global `<config dir>/agents/*.md` (the config dir is `OIR_CONFIG_DIR`, else `$XDG_CONFIG_HOME/oir` or `~/.config/oir`) and project `<cwd>/.oir/agents/*.md`; a project template overrides a same-named global one (including the built-in `general`).
- The template name is the file stem without `.md`; the file body is that subagent's system prompt, appended after the base prompt inherited from the parent session.
- Frontmatter fields: `description` (required, one line, shown in the tool description list), `model` (optional, defaults to the parent session's model), `effort` (optional, defaults to the current turn's effort), `context` (`fresh` / `fork`, default `fresh`), `background` (default `true`). `context` / `background` defaults apply only when the call does not set them explicitly.
- Files that fail to parse (missing description, invalid context, unreadable) are skipped without affecting other templates or the turn.

Example (`.oir/agents/finder.md`):

    ---
    description: Search-only subagent that reports evidence and edits nothing
    effort: low
    ---
    You only search and report evidence (paths, line numbers, command output); never edit any file.

## Built-in general and tool hiding

- A built-in `general` template is provided by default (its body is the former worker prompt: inherit the parent base and tools, do only the assigned task, never spawn further). Subagents do not spawn subagents. The config key `subagent_general: false` disables it (file templates still load; see the [Configuration guide](/docs/configuration/)).
- **When no template is available at all** (general disabled and no template files, or `subagents: off`), the `agent` tool disappears entirely: not in the top-level tool list, not in the codemode reachable set or its declared types, and not in the prompt's `<codemode>` section. `subagents: off` keeps its existing semantics (`explicit` is unchanged).

## Report files

- Every finished subagent report (foreground, background, or killed) is written to `oir/agent-<8hex>-report.md` under the system temp directory; an empty report or a write failure leaves the path empty and never fails the turn. A killed child's report body is the cancellation note.
- A background `agent_report` event payload carries a `path` field; the rendered parent message adds a `report: <path>` line right after the `[agent … · status · id …]` header (omitted when the path is empty).
- A root `-p` turn writes its final assistant text to the same kind of file for JSON/stream-json results and exposes the path as `report_path`; plain-text output is unchanged and skips the report file.

## Config and limits

- `subagents`: `on` (default) / `explicit` / `off`, also accepting booleans (true=on, false=off); `explicit` currently behaves the same as `on`; `off` forbids every agent action and hides the tool.
- `subagent_general`: boolean, default `true`, disables the built-in general template.
- `subagent_max_parallel` defaults to 20 and `subagent_max_depth` to 1; depth is counted from root 0 and new children are rejected once `max_depth` is reached (prompt-with-child continue/steer and kill allocate no session and ignore depth, but with no templates at all the tool is hidden).
- Child sessions link to the parent Turn through the parent session, spawn event and agent fields (the agent field is the template name); a direct `agent` call also records `agent_spawn` / `agent_report` events, while inner codemode script calls do not write an outer `agent_spawn` (see [Sessions and event store](/docs/sessions/)).
