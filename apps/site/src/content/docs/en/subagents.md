---

title: Subagents
description: Background subagents — agent_prompt / agent_steer / agent_kill, preset templates (agents/*.md only, no built-in template), fresh / fork context, and concurrency limits.
order: 4
section: capabilities
---

# Subagents

Built-in subagents: the `agent_prompt`, `agent_steer`, and `agent_kill` tools send tasks in parallel to background subagents, and the main session collects the results. In codemode scripts, call them as `tools.agent_prompt({...})`.

## The three tools

| Tool           | Purpose                                                                                         |
| -------------- | ----------------------------------------------------------------------------------------------- |
| `agent_prompt` | Start a new job (requires `preset`), or pass a `job_id` to run another round on a finished job. |
| `agent_steer`  | Add an instruction to a running or queued job.                                                  |
| `agent_kill`   | Cancel the job's current round. `agent_prompt` can resume the job later.                        |

Parameters: `agent_prompt` takes `task` (required), `preset` (required for a new job), `job_id`, `context` (`fresh` / `fork`), `workdir`, `name`, and `timeout_ms`; `agent_steer` takes `task` and `job_id`; `agent_kill` takes `job_id`.

A new job always runs in the background, and the call returns an ack with `job_id` at once. Use `Promise.all` to start a batch:

```ts
const acks = await Promise.all([
  tools.agent_prompt({ task: "Map the build scripts and dependencies", preset: "finder" }),
  tools.agent_prompt({ task: "Map the CLI flags and exit codes", preset: "finder" }),
]);
log({ acks });
```

When a report is ready, it returns to the parent session as `<agent-result>`. `context` defaults to `fresh`, which passes only the task. `fork` also passes the parent history up to the spawn point. For the concurrency limit, report paths, and nesting rules, see [How it works](/docs/architecture/).

## Preset templates

Each job's role comes from its preset. A preset is a markdown file at `<config dir>/agents/*.md` or `<cwd>/.oir/agents/*.md`. The file name without `.md` is the preset name, and the body becomes the subagent's system prompt. For frontmatter fields, see the [Configuration guide](/docs/configuration/).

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

oir has no built-in presets. With no template files, the three `agent_*` tools do not appear in the tool surface. The same holds when the current turn is not allowed to spawn.

## Relationship to Peer

This page covers subagents inside one runtime (`agent_*` tools). Calling an external coding-agent harness as a persistent colleague is a separate capability: the **Peer** (`peer_*` tools). See [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/).
