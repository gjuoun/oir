---

title: Subagents
description: Background subagents — agent_prompt / agent_steer / agent_kill, preset templates (agents/*.md only, no built-in template), fresh / fork context, and concurrency limits.
order: 4
section: capabilities
---

# Subagents

oir ships built-in subagents: three tools — `agent_prompt`, `agent_steer`, and `agent_kill` — fan work out to background subagents and deliver reports back to the parent session. Like local tools, they are called from a codemode script as `tools.agent_prompt({...})`.

## The three tools

| Tool           | Fields                                                                                                                                                                                                                                                                                                                                 | What it does                                                                                                                                                        |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `agent_prompt` | `task` (required), `job_id` (optional), `preset` (required to start a new job; omit when continuing via `job_id`), `context` (`fresh` / `fork`, default `fresh`), `workdir` (optional, working directory for a new job), `timeout_ms` (optional, new or continued, counted from submit: cancels and settles cancelled/outcome=timeout) | Without `job_id`: start a new job. With `job_id`: run another round on a finished job (context kept).                                                               |
| `agent_steer`  | `task`, `job_id` (both required)                                                                                                                                                                                                                                                                                                       | Add instructions to a running or queued job.                                                                                                                        |
| `agent_kill`   | `job_id` (required)                                                                                                                                                                                                                                                                                                                    | Cancel the job's current turn, kill jobs it owns and discard queued steer/pending; parent gets one cancelled report; it can still be continued with `agent_prompt`. |

- A new job always runs in the background: the call enqueues the job and immediately returns an ack with a `job_id`. Use `Promise.all` to fan out a batch at once:

```ts
const acks = await Promise.all([
  tools.agent_prompt({ task: "Check build scripts and dependencies", preset: "finder" }),
  tools.agent_prompt({ task: "Audit CLI flags and exit codes", preset: "finder" }),
]);
log({ acks });
```

- Jobs run immediately and concurrently on independent executor threads (one daemon-wide FIFO slot counter; see the limit below). At the next step boundary — and at turn end — the parent waits for its notify jobs to settle, then injects their reports in order as `<agent-result job-id="…" name="…" outcome="…">` `context` events (the body is the report itself).
- `context: fresh` (default) gives the subagent only the task; `fork` also carries the parent conversation up to the spawn point.
- `workdir` (optional): the working directory of a new job — the child session's cwd (relative paths in `read` / `write` / `edit` / `bash` resolve against it). Relative paths resolve against the parent session's cwd and must name an existing directory or the call errors. Omitting it (or passing whitespace only) inherits the parent cwd; it is ignored when `job_id` continues a job, which keeps its original cwd.
- Calling `agent_prompt` with `job_id` on a running or queued job errors — use `agent_steer`. Calling `agent_steer` on an idle job errors — use `agent_prompt`. Calling `agent_kill` on an idle job is an idempotent no-op. `agent_kill` recursively kills the jobs the target owns (bash/agent/peer children) and discards queued steer and stale pending results — queued steers never run afterwards and the parent receives one cancelled report.

## Preset templates

Each job's role and constraints come from its **preset** (template): a markdown file with frontmatter. The file name without `.md` is the preset name, and the body becomes the subagent's system prompt.

- Locations: global `<config dir>/agents/*.md` and project `<cwd>/.oir/agents/*.md` (a project template overrides a same-named global one). Both directories are included in the daemon config cache fingerprint so edits invalidate the cache automatically.
- No built-in template: presets come only from your own files in these two directories. Starting a new job requires `preset` (omitting it without a `job_id` errors and lists the available preset names); continuing a finished job via `job_id` may omit it.
- Frontmatter:
  - `description` (required): one-line summary listed under `agent_prompt`'s available presets.
  - `model` (optional): model id override; defaults to the parent session's model.
  - `effort` (optional): reasoning effort override; defaults to the parent turn.
  - `context` (optional): `fresh` or `fork`, default `fresh`.
  - `tools` (optional): inner-tool allowlist (a flow list `[read, bash]` or comma-separated names covering built-ins and `mcp__*`); omitted allows all tools.
  - Unknown keys are ignored.

Example (`.oir/agents/finder.md`):

```text
---
description: Finds evidence only; never edits files
effort: low
tools: [read, bash]
---
Search and report evidence only (paths, line numbers, command output); do not edit any file.
```

## No templates, no subagent tools

There is no built-in default preset: to use subagents, write template files yourself in `<config dir>/agents/*.md` or `<cwd>/.oir/agents/*.md` in the format above (see `finder.md`; for a general-purpose worker, drop in your own `worker.md` describing the role). When the current turn may not spawn (a subagent session can never spawn, so the effective depth limit is 1), or when there are no template files at all, the `agent_prompt` / `agent_steer` / `agent_kill` tools are not declared at all. Setting `subagents` to `false` or `"off"` is still a config error, and `"explicit"` appends a hint asking to use subagents only on explicit request.

A subagent's system prompt is the shared `base` + `<active_agent name="…"/>` + template body + `<codemode>` + inherited `<project_context>` and `<cwd>`. Root-only `append_system_prompt*` is never passed to subagents.

## Parallelism, depth, and reports

- `subagent_max_parallel`: defaults to **20** (≥ 1), one daemon-wide count: queued+running subagent jobs are counted together and each spawn is admitted against its own limit, waiting FIFO for a slot (cancellably) when full — not a separate pool per session or batch (codemode spawn prep included).
- The `subagent_max_depth` config key was removed (OIR-175): subagents cannot nest, and a subagent session declares none of the six `agent_*` / `peer_*` tools (`job_*` / `process` stay available; a template listing `process` also admits all three `job_*`, while a single `job_*` entry does not admit the `process` alias); writing the key again is a removed-key config error.
- When a job finishes normally, its final report is written to `oir/agent-<8hex>-report.md` in the system temp dir and the parent message no longer carries a `report: <path>` line — the path lives only in the result event payload's `path` field (that job's own path). The result JSON's `report_path` is a different file: the root session's final text for the turn, written out only for `--output-format json` / `stream-json`, not an individual job's report.
- Before a child session settles its terminal report, live jobs it owns (including `notify=false`) are reclaimed: when the child session exits those jobs are killed, so a long-running server started inside a subagent/peer session dies with it (root-session `notify=false` jobs stay until registry eviction).

## Relationship to Peer

This page covers single-runtime Subagents (`agent_*` tools). **Peer** — calling an external coding harness (an ACP peer) as a persistent colleague — is a separate capability line (`peer_*` tools); see [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/).
