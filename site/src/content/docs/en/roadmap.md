---

title: Roadmap
description: Planned directions — throwaway runs, Peer, and Swarm evolution (not yet implemented).
order: 12
section: internals
---

# Roadmap

> **Status notice**: Everything on this page is **Planned** and **not yet implemented**. There are no corresponding CLI flags, config keys, or tool APIs today. For what ships right now, see [Quick start](/docs/getting-started/), [CLI reference](/docs/cli/), and [Swarm](/docs/subagents/).

## Status overview

| Area           | Status  | Summary                                                              |
| -------------- | ------- | -------------------------------------------------------------------- |
| Throwaway runs | Planned | Ephemeral, leave-no-trace run direction (not yet implemented)        |
| Peer           | Planned | Calling external coding-agent harnesses as persistent collaborators  |
| Swarm          | Shipped | Single-runtime background subagent swarm (further evolution planned) |

## Throwaway runs (Planned)

**Planned, not yet implemented.** A direction for one-off runs that leave no persistent session state behind. CLI flags, storage behavior, and contract details are not yet decided, so none are specified here.

## Peer (Planned)

**Planned, not yet implemented.** Calling external coding-agent harnesses as persistent collaborators, extending oir beyond in-runtime subagents to cross-harness collaboration. Protocols, interfaces, and configuration are not yet finalized.

## Swarm evolution

Single-runtime [Swarm](/docs/subagents/) ships today (`agent_prompt` / `agent_steer` / `agent_kill`, built-in `worker` plus `agents/*.md` presets, `fresh` / `fork` context, `subagent_max_parallel` defaulting to 20, and reports back to the parent session). Further Swarm evolution will build toward multi-collaborator orchestration; until shipped, both **Peer** and **throwaway runs** remain planned items only.
