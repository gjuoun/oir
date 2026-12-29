---

title: Built-in tools
description: The local tools read, media_read, write, edit, bash, job_list, job_status, job_kill and the process alias, plus background jobs and long output.
order: 2
section: capabilities
---

# Built-in tools

The model only sees one top-level tool, `codemode`: the local tools below (and [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) tools) are called from a codemode script with `tools.<name>(args)`, see [codemode sandbox](/docs/codemode/).

| Tool         | What it does                                                                                                                                                      |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | Read a text file (`start_line` / `end_line` select lines, numbered) or list a directory; image files point you to `media_read`.                                   |
| `media_read` | Let the model look at an image (png / jpeg / gif / webp / bmp) and answer a question about it; oversized images are scaled down automatically.                    |
| `write`      | Create or overwrite a file, creating parent directories.                                                                                                          |
| `edit`       | Exact text replacement via `edits: [{old_string, new_string}]`; each `old_string` must match exactly once, all or nothing.                                        |
| `bash`       | Run a shell command in cwd; `background: true` returns a background job immediately; optional `timeout_ms` kills the process group and settles cancelled/timeout. |
| `job_list`   | List this session's bash/agent/peer jobs (id, kind, state, elapsed, name).                                                                                        |
| `job_status` | Inspect one job's state and output tail (`tail_lines` defaults to 50); another session's job returns unknown job.                                                 |
| `job_kill`   | Kill a job: bash kills the process group, agent/peer cancel the current turn (queued steers are cleared too).                                                     |
| `process`    | One-round alias routing by `action` (list/status/kill) to the job_* tools above; prefer job_*.                                                                    |

## Background jobs

`bash` waits synchronously by default, for up to 30 seconds (5 seconds for known-long commands such as `cargo test/build/check/clippy` and `scripts/check.sh`); if the command is still running after that it turns into a background job and keeps going. `background: true` returns `[job <id> pid <n>]` immediately.

`bash` accepts an optional per-call `timeout_ms` (background and foreground, counted from start): on expiry it kills the process group and settles cancelled / outcome=timeout; a foreground expiry returns a timeout result text and injects no extra `<bash-result>` (without `timeout_ms`, the 30 s deadline still promotes to background). When a background job finishes, its result arrives in a later step as `<bash-result job-id="…">` — so **do not poll**, just wait for it; a single `-p` run woken by background jobs keeps running follow-up turns per wake round. Use `job_list` to list only this session's jobs, `job_status` to read the output tail (agent/peer tails are read live from the child session), and `job_kill` to terminate a job (also recursively kills the jobs it owns, discards queued steer and stale pending results, and leaves the parent exactly one cancelled report); `process` remains as an alias for one round. The poll limit (the primary poll tools are `job_list` / `job_status`; `process` `status` / `list` also count; 5 job queries in the last 10 tool calls) triggers only while a `notify: true` job is running — never when no notify job is live. A job started with `notify: false` does not wake the session when it finishes, which suits servers and watchers; such a job follows the session that started it and is killed when a child session exits — a server started inside a subagent/peer session dies with it (root-session notify=false jobs stay until registry eviction).

## Long output

When a `read`, `bash`, `job_status`, `codemode`, or MCP result exceeds 50,000 bytes, the full output is saved under `tool-output/<session>/` in the config directory and the tool returns a head/tail preview plus the file path (4 KiB head / 12 KiB tail for shell tools; 12 KiB head / 4 KiB tail for file, codemode, and MCP results); page through it with `read` or search it with `bash`. `write` / `edit` only return a receipt and are never capped.
