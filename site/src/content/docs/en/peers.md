---

title: Peers
description: Call an external coding harness (ACP) as a colleague — peer_prompt / peer_steer / peer_kill, background peer jobs, peer-result reports, and concurrency limits.
order: 6
section: peer
---

# Peers

A peer is a coding agent with its own loop, context, tools, and model (an external harness). The main agent delegates to it like a colleague through three tools — `peer_prompt`, `peer_steer`, and `peer_kill` — called from a codemode script as `tools.peer_prompt({...})`.

When no valid peer template is configured, none of the three tools appear on the tool surface.

The template `type` must be `acp` (an external coding harness over ACP, stdio JSON-RPC). Template location, fields, and examples are in [Peer templates](/docs/peer-templates/).

## The three tools

- New jobs always run in the background: the call returns a JSON ack (`job_id`, `peer`, `status: "running"`) immediately without blocking the current step.
- The first `session/prompt` carries two text blocks (the template body role prompt + `task`; only `task` when the body is empty); later turns send only `task`. See [Peer templates](/docs/peer-templates/).
- On completion the result is injected into the parent session at the next step boundary as `<peer-result job-id="…">`, whose JSON carries `status`, `report`, `transcript_path`, and `usage`. `report` is the concatenated assistant text of the turn (`agent_message_chunk` concatenation).
- `peer_prompt` with a `job_id` whose job is still running errors and directs you to `peer_steer`; `peer_steer` on a non-running job errors and directs you to `peer_prompt` (with `job_id`).
- Model, effort, and mode live in the template only — the tools take no such arguments.
- `workdir` (optional, new jobs only): the peer's working directory — the child process cwd and the `session/new` cwd. Precedence: call argument > parent session cwd. Relative paths resolve against the parent cwd and must name an existing directory (a missing or non-directory path errors immediately without taking a concurrency slot); a blank value errors; `workdir` is ignored when continuing via `job_id`.
- `timeout_ms` (optional, new and continued jobs, counted from registration): on expiry it cancels the current turn and emits a single terminal `outcome=timeout` report; omit for no timeout.

`peer_steer` sends the text as a second `session/prompt` on the same session (the harness hands the current turn over to it; if the harness refuses while busy, the text is re-sent as the next prompt of the same round once the active prompt settles). The ack has **no** `fallback` when the text reached the running round; if the session is not running yet, between turns, or being cancelled, it falls back to queueing with `fallback: true`. At most 64 queued steers (more error).

`peer_kill` cancels the job's current turn (session kept, resumable with `peer_prompt` + `job_id`); idle jobs return an idempotent ack (`status: "idle"`). Missing or unknown `job_id` returns an error (`is_error`). Kill also recursively kills the jobs this job owns (bash/agent/peer children) and discards already-queued fallback steers and stale pending results (queue and steer handle cleared before cancel), so queued steers never run afterwards; the parent receives one cancelled report (a job cancelled while still starting is the exception: its queued steers are dropped with an error report).

## Concurrency limit

The number of simultaneously running peer jobs is capped by the `peer_max_parallel` config key (default 10), independent of the subagent limit. At the cap, a new or continuing `peer_prompt` errors immediately instead of queueing.

## oir peers

`oir peers` lists every effective peer template, one per line with `|`-separated fields: `name | kind | [cmd: … | ]desc: … | [model: … | ][effort: …]`. `model` / `effort` come from the template; when omitted the segment is left out (the harness's own default applies). Template files that failed to parse are listed as `<name> ERROR <message>` rows; template parse errors do not change the exit code (still 0; only failing to load the config itself exits 2):

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode (helium low) | model: gemini-helium-low
```

## Records

Every peer job gets its own session record in the store (template, per-turn status and report, transcript path, usage), and the job session only records peer events. Process output is kept at `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`, and harness stderr at the sibling `peer-<job_id>-stderr.log` (private `0600`); peer `usage` is ledgered separately (marked external) and is **not** added to the parent session's token or cost totals, though the `usage` JSON still appears in the `<peer-result>` text. Idle peer sessions are kept for continuation by default; at the 512-entry registry cap the least-recently-used idle jobs are evicted (their children terminated); when the daemon exits, every peer child process is terminated.

## Trust and security

- Project templates under `<cwd>/.oir/peers/*.md` allow no peer templates at all. `type: acp` runs external commands with the daemon environment and belongs only in the user config dir `peers/`; a project-layer peer template is rejected as an ERROR (and overrides a same-named global template, fail-closed).
- ACP child processes inherit the daemon's environment, then layer the template's `env` on top.
- ACP permission requests pick an allow option automatically (`allow_always` first, then any `allow*`; otherwise they are answered `cancelled`) — only point templates at harnesses and working directories you trust.

## Limitations

- Legacy `type: oir` templates were removed: the template file errors with a migration hint — use a subagent template under `agents/*.md` instead.
- `peer_steer` is delivered as a second `session/prompt` on the same session (ACP has no dedicated steer method): a harness that hands the turn over ends the earlier prompt with `end_turn` first and the round settles on the steer prompt's response; a harness that refuses the second prompt while busy gets the text re-sent as the next prompt of the same round. `peer_kill` cancels the current turn, recursively kills the jobs that job owns, and discards already-queued fallback steers and stale pending results — queued steers never run afterwards and the parent gets one cancelled report (except a job cancelled while still starting, whose queued steers surface as an error report).
- If a job child dies, the session is resumed with `session/load` when the harness supports it; otherwise the call errors and asks for a new job.
- A peer job has no daemon session lease, so `oir session stop <peer_job_id>` reports not running — use `peer_kill` / `job_kill` to terminate a peer.
