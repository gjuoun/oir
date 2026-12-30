---

title: Peers
description: Call an external coding harness (ACP) as a colleague — peer_prompt / peer_steer / peer_kill, background peer jobs, peer-result reports, and concurrency limits.
order: 6
section: peer
---

# Peers

A peer is an external coding agent with its own loop, context, tools, and model. The main agent starts work with `peer_prompt`, the same way it would ask a colleague. The result returns to the parent session at a later step as `<peer-result>`.

```ts
const ack = await tools.peer_prompt({ task: "Add unit tests to the parser module" });
log({ ack });
```

## The three tools

- `peer_prompt`: start a new job, which returns an ack with `job_id` at once and runs in the background. Or continue a finished job by passing its `job_id`.
- `peer_steer`: add an instruction to a running job.
- `peer_kill`: cancel the job's current turn. The session is kept, so `peer_prompt` can continue it later.

Parameters: `peer_prompt` takes `task` (required), `job_id`, `workdir`, `name`, and `timeout_ms`; `peer_steer` takes `task` and `job_id`; `peer_kill` takes `job_id`.

Without a valid peer template, these three tools do not appear in the tool surface. For the template location and fields, see [Peer templates](/docs/peer-templates/). Model, effort, and mode are set only in the template. The tool arguments have no such fields.

For the ack fields, steer delivery rules, concurrency limit, record paths, and registry cap, see [How it works](/docs/architecture/).

## oir peers

`oir peers` lists every effective peer template, one per line, with `|`-separated fields: `name | kind | [cmd: … | ]desc: … | [model: … | ][effort: …]`. A template that fails to parse is listed as a `<name> ERROR <message>` row. The exit code stays 0.

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode (helium low) | model: gemini-helium-low
```

## Trust and security

- Project templates under `<cwd>/.oir/peers/*.md` allow no peer templates. `type: acp` runs external commands and inherits the daemon environment, so templates belong only in the user config directory `peers/`. A project-layer template is rejected as an ERROR and overrides a same-named global template (fail-closed).
- ACP child processes inherit the daemon's environment, then layer the template's `env` on top.
- ACP permission requests pick an allow option automatically. Point templates only at harnesses and working directories you trust.

For process-level limits and recovery rules (session resume, and peers having no session lease), see [How it works](/docs/architecture/).
