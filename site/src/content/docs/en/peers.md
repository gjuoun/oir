---

title: Peers
description: Call an external coding harness (ACP) or another oir session as a colleague — peer_prompt / peer_steer / peer_kill, background peer jobs, peer-result reports, and concurrency limits.
order: 6
section: peer
---

# Peers

A peer is a coding agent running outside oir (an external harness, or another oir session): it has its own loop, context, tools, and model. The main agent delegates to it like a colleague through three tools — `peer_prompt`, `peer_steer`, and `peer_kill` — called from a codemode script as `tools.peer_prompt({...})`.

When no peer template is configured, none of the three tools appear on the tool surface.

## Supported peer types

The template's `type` field selects the kind of peer:

| Type        | What it is                                                   | Status                                      |
| ----------- | ------------------------------------------------------------ | ------------------------------------------- |
| `type: acp` | An external coding harness over ACP (stdio JSON-RPC)         | Supported                                   |
| `type: oir` | A new oir session in the same daemon, with a different model | First version planned (not yet implemented) |

Template location, fields, and examples are in [Peer templates](/docs/peer-templates/).

## The three tools

| Tool          | Fields                                                                  | What it does                                                                                                                          |
| ------------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `peer_prompt` | `task` (required), `job_id` (optional), `peer` (required for a new job) | Without `job_id`: start a new peer job. With `job_id`: continue a finished job in the same session (context kept)                     |
| `peer_steer`  | `task`, `job_id` (both required)                                        | Queue extra instructions for a running job; delivered as the next prompt when the current turn settles (ack carries `fallback: true`) |
| `peer_kill`   | `job_id` (required)                                                     | Cancel the job current turn (the session is retained and can continue); a no-op for idle jobs                                         |

- New jobs always run in the background: the call returns a JSON ack (`job_id`, `peer`, `status: "running"`) immediately without blocking the current step.
- On completion the result is injected into the parent session at the next step boundary as `<peer-result job-id="…">`, carrying `status`, the final assistant text as `report`, `transcript_path`, and `usage`.
- `peer_prompt` with a `job_id` whose job is still running errors and directs you to `peer_steer`; `peer_steer` on an idle job errors and directs you to `peer_prompt`.
- Model, effort, and mode live in the template only — the tools take no such arguments.

## Concurrency limit

The number of simultaneously running peer jobs is capped by the `peer_max_parallel` config key (default 4), independent of the subagent limit. At the cap, a new `peer_prompt` errors immediately instead of queueing.

## oir peers

`oir peers` lists every effective peer template (name, type, command, description, model) plus an error row for each template file that failed to parse:

```console
$ oir peers
agy acp agy acp --dangerously-skip-permissions agycode (helium low) gemini-helium-low
```

## Records

Every peer job gets its own session record in the store (template, per-turn status and report, transcript path, usage). Process output is kept at `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`; peer token usage is ledgered separately (marked external) and never enters the parent context or cost totals. Idle peer sessions are not reaped; when the daemon exits, every peer child process is terminated.

## Limitations

- Only `type: acp` harnesses (stdio JSON-RPC) are implemented; the first version of `type: oir` is still planned, and other transports are out of scope for this version.
- `peer_steer` queues behind the current turn instead of injecting mid-turn.
- If a job child dies, the session is resumed with `session/load` when the harness supports it; otherwise the call errors and asks for a new job.
- ACP permission requests are always auto-allowed — only point templates at harnesses and working directories you trust.
