---

title: Swarm workflow
description: The default swarm scaffold — a copyable workflow doc plus researcher / builder / reviewer role templates, with no workflow engine.
order: 5
section: capabilities
---

# Swarm workflow

oir ships no workflow engine (and no `--workflow` flag): parallel orchestration is the main session dispatching subagents from codemode with `agent_prompt` / `agent_steer` / `agent_kill`, with reports returning as messages. This page provides a default swarm scaffold — one workflow document plus three role templates — ready to use as-is or adapt to your habits.

## Downloads

- Workflow document: [swarm.md](/workflows/en/swarm.md)
- Role templates: [researcher.md](/workflows/en/swarm/researcher.md) · [builder.md](/workflows/en/swarm/builder.md) · [reviewer.md](/workflows/en/swarm/reviewer.md)

## How to use it

1. **(Required) Paste the workflow into your prompt**: open [swarm.md](/workflows/en/swarm.md), paste the whole document into your prompt (or have the main session read it first), together with your task and acceptance criteria. The main session then follows the loop in the doc: recon → split → dispatch with `Promise.all` in a single codemode call → end the turn and wait for reports → send reviewer findings back to the same builder via `agent_prompt({ job_id })` → run the gate.
2. **(Optional) Install the role templates as presets**: copy `researcher.md`, `builder.md`, and `reviewer.md` into the global templates directory `~/.config/oir/agents/` (the `agents/` folder of the config directory; see [Config location and schema](/docs/config-location/) for the resolution rules), or the project-level `<cwd>/.oir/agents/`. Dispatch with `preset: "researcher"` etc. and the role constraints (evidence only / write only your scope / review the diff only) apply automatically; without templates, stating the role constraint in each `task` works just as well.

Templates are standard subagent preset files: the frontmatter needs only the required `description`; `model` / `effort` / `context` are optional (omitted means inherit from the main session). All three set `context: fresh`; researcher and reviewer also carry an inner-tool allowlist `[read, bash]`, enforcing "never edits" at the tool layer.

## Roles at a glance

| Role                        | Responsibility                                                                   |
| --------------------------- | -------------------------------------------------------------------------------- |
| Orchestrator (main session) | Split, dispatch, collect, run the gate                                           |
| researcher                  | Evidence only (paths, line numbers, command output); never edits                 |
| builder                     | Writes code; one owner per non-overlapping file scope                            |
| reviewer                    | Reads only the diff and acceptance criteria; `PASS` or findings with `file:line` |

## When not to swarm

One- or two-file fixes, exploratory debugging that needs rapid trial and error, and work whose scopes overlap or must run strictly in sequence — do those directly in the main session. If the acceptance criteria are unclear, write them down first (or dispatch a researcher), then decide whether to parallelize.

## About web search

oir has no built-in web search. For external sources, configure an MCP server that provides search, or use a peer that has search built in. With neither, researchers stick to evidence from the repository and local commands and mark conclusions "not verified online". See [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) for the underlying mechanics.
