---

title: Peers
description: Call an external coding harness (ACP) or another oir session as a colleague — peer_prompt / peer_steer / peer_kill, background peer jobs, peer-result reports, and concurrency limits.
order: 6
section: peer
---

# Peers

A peer is a coding agent with its own loop, context, tools, and model (an external harness, or another oir session in the same daemon). The main agent delegates to it like a colleague through three tools — `peer_prompt`, `peer_steer`, and `peer_kill` — called from a codemode script as `tools.peer_prompt({...})`.

When no valid peer template is configured, or inside a `type: oir` peer session, none of the three tools appear on the tool surface (`type: oir` peers cannot spawn nested peers).

## Supported peer types

The template's `type` field selects the kind of peer:

| Type        | What it is                                                   | Status                    |
| ----------- | ------------------------------------------------------------ | ------------------------- |
| `type: acp` | An external coding harness over ACP (stdio JSON-RPC)         | Supported                 |
| `type: oir` | A new oir session in the same daemon, with a different model | Supported (first version) |

Template location, fields, and examples are in [Peer templates](/docs/peer-templates/).

## The three tools

| Tool          | Fields                                                                                                                         | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `peer_prompt` | `task` (required), `job_id` (optional), `peer` (required for a new job), `workdir` (optional, working directory for a new job) | Without `job_id`, `peer` is required to start a new job. With `job_id`, continues the same session (context kept). Passing `job_id` and `peer` together, a whitespace-only `task`, or an empty-string `job_id` errors                                                                                                                                                                                                                                                                                                                                                                                                 |
| `peer_steer`  | `task`, `job_id` (both required)                                                                                               | Send extra instructions to a running job: a running `type: oir` peer injects them natively at the next step boundary; a `type: acp` peer sends them as a second `session/prompt` on the same session (the harness hands the current turn over to it; if the harness refuses while busy, the text is re-sent as the next prompt of the same round once the active prompt settles). The ack has **no** `fallback` when the text reached the running round; if the session is not running yet, between turns, or being cancelled, it falls back to queueing with `fallback: true`. At most 64 queued steers (more error) |
| `peer_kill`   | `job_id` (required)                                                                                                            | Cancel the job's current turn (session kept, resumable with `peer_prompt` + `job_id`); idle jobs return an idempotent ack (`status: "idle"`). Missing or unknown `job_id` returns an error (`is_error`). Already-queued fallback steers still run as the next turn after kill (except a job cancelled while still starting: its queued steers are dropped with an error report)                                                                                                                                                                                                                                       |

- New jobs always run in the background: the call returns a JSON ack (`job_id`, `peer`, `status: "running"`) immediately without blocking the current step.
- The first prompt carries the template body (role prompt): `type: acp` sends two text blocks in the first `session/prompt` (or only `task` if the body is empty); `type: oir` joins the body and `task` into one prompt (`role` + blank line + `task`; only `task` when the body is empty); later turns send only `task`. See [Peer templates](/docs/peer-templates/).
- On completion the result is injected into the parent session at the next step boundary as `<peer-result job-id="…">`, whose JSON carries `status`, `report`, `transcript_path`, and `usage`. `report` is the concatenated assistant text of the turn (for `type: acp` it concatenates `agent_message_chunk`; for `type: oir` it joins each round's non-empty result when the turn does not end in error, and takes the last error round's error text when it does; not guaranteed to be only the final segment).
- `peer_prompt` with a `job_id` whose job is still running errors and directs you to `peer_steer`; `peer_steer` on a non-running job errors and directs you to `peer_prompt` (with `job_id`).
- Model, effort, and mode live in the template only — the tools take no such arguments.
- `workdir` (optional, new jobs only): the peer's working directory — for `type: acp` it is the child process cwd and the `session/new` cwd; for `type: oir` it becomes the peer session's cwd. Precedence: call argument > template frontmatter `workdir` > parent session cwd. Relative paths resolve against the parent cwd and must name an existing directory (a missing or non-directory path errors immediately without taking a concurrency slot); an empty string errors; `workdir` is ignored when continuing via `job_id`.

## Concurrency limit

The number of simultaneously running peer jobs is capped by the `peer_max_parallel` config key (default 10), independent of the subagent limit. At the cap, a new or continuing `peer_prompt` errors immediately instead of queueing.

## oir peers

`oir peers` lists every effective peer template, one per line with `|`-separated fields: `name | kind | [cmd: … | ]desc: … | [model: … | ][effort: …]`. A `type: oir` row has no `cmd` segment; `model` / `effort` come from the template, and a `type: oir` template that omits them shows the config's global default (`model` / `effort`), while a `type: acp` template that omits them leaves the segment out (the harness's own default applies). Template files that failed to parse are listed as `<name> ERROR <message>` rows; template parse errors do not change the exit code (still 0; only failing to load the config itself exits 2):

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode (helium low) | model: gemini-helium-low
helper | oir | desc: Local oir peer (same daemon, separate session) | model: group/flash | effort: high
```

## Records

Every peer job gets its own session record in the store (template, per-turn status and report, transcript path, usage). A `type: oir` job is a normal root oir session (visible in `oir session list`, session id = `job_id`, DB `sessions.agent` column = `peer:<template name>`, `oir session list` title = `peer <template name>`), but it is **never** picked by `oir -c` as the directory's latest session and declares no peer tools (cannot spawn nested peers); a `type: acp` job session only records peer events. Process output is kept at `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`, and harness stderr at the sibling `peer-<job_id>-stderr.log` (private `0600`); peer `usage` is ledgered separately (marked external) and is **not** added to the parent session's token or cost totals, though the `usage` JSON still appears in the `<peer-result>` text. Idle peer sessions are kept for continuation by default; at the 512-entry registry cap the least-recently-used idle jobs are evicted (their children terminated); when the daemon exits, every peer child process is terminated.

## Trust and security

- Project templates under `<cwd>/.oir/peers/*.md` allow `type: oir` only (prompt-only, same trust level as project subagent templates). `type: acp` runs external commands with the daemon environment and is only allowed in the user config dir `peers/`; a project-layer `type: acp` template is rejected as an ERROR. Same-named project `type: oir` templates still override global ones.
- ACP child processes inherit the daemon's environment, then layer the template's `env` on top.
- ACP permission requests pick an allow option automatically (`allow_always` first, then any `allow*`; otherwise they are answered `cancelled`) — only point templates at harnesses and working directories you trust.

## Limitations

- The first version of `type: oir` works only inside the same daemon: cwd defaults to the parent session's (a template `workdir` or a call-argument `workdir` overrides it; ignored on continuation), and there is no remote host, other daemon, or attaching to an existing session; it can only be called from a parent session inside the daemon (every CLI prompt run goes through the daemon), and a parent without a daemon host reports an error.
- `type: oir` peers cannot open nested peers (peer tools are not declared inside them).
- Transports beyond `type: acp` (such as shadow-agent) are out of scope for this version.
- For `type: acp` peers, `peer_steer` is delivered as a second `session/prompt` on the same session (ACP has no dedicated steer method): a harness that hands the turn over ends the earlier prompt with `end_turn` first and the round settles on the steer prompt's response; a harness that refuses the second prompt while busy gets the text re-sent as the next prompt of the same round. `peer_kill` cancels only the current turn, so already-queued fallback steers still run as the next turn (except a job cancelled while still starting).
- If a job child dies, the session is resumed with `session/load` when the harness supports it; otherwise the call errors and asks for a new job.
