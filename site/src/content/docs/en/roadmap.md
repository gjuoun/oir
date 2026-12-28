---

title: Roadmap
description: Planned directions — next steps for Peer and subagent orchestration evolution (not yet implemented).
order: 13
section: internals
---

# Roadmap

> **Status notice**: Everything on this page is **Planned** and **not yet implemented**. There are no corresponding CLI flags, config keys, or tool APIs today. For what ships right now, see [Quick start](/docs/getting-started/), [CLI reference](/docs/cli/), [Subagents](/docs/subagents/), and [Peers](/docs/peers/).

## Peer next steps

`type: acp` and `type: oir` (first version) ship today: call an external coding harness as a colleague over ACP, or start a new oir session in the same daemon with a different model (`peer_prompt` / `peer_steer` / `peer_kill` — see [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/)). Planned directions:

- **`type: shadow`**: through the shadow-agent HTTP+SSE API.
- **Remote and reuse**: oir on a remote host (`host:`), attach to an existing session (`session:`), another daemon (`config_dir:`).
- **Multi-agent orchestration**: higher-level multi-peer task dispatch and aggregation (concurrent peer jobs up to `peer_max_parallel` already ship today).
- **`oir acp` server**: make oir itself an ACP agent that external clients can connect to (the reverse of [Host mode](/docs/host/), which already ships with oir acting as the ACP client).
- **Permissions and progress**: permission approval UI, and live progress streams (today only the final report).
- **Native steer**: mid-turn injection for `type: acp` (such as an agy native steer hook spool) instead of its current queue fallback (`type: oir` already steers natively).

## Subagent orchestration evolution

Single-runtime [Subagents](/docs/subagents/) ship today (`agent_prompt` / `agent_steer` / `agent_kill`, built-in `worker` plus `agents/*.md` presets, `fresh` / `fork` context, `subagent_max_parallel` defaulting to 20, and reports back to the parent session). Further evolution will build toward multi-collaborator orchestration.
