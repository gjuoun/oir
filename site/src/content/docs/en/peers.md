---

title: Peers
description: Call an external coding harness (ACP) as a colleague via peer templates — peer_prompt / peer_steer / peer_kill, background peer jobs, peer-result reports, and concurrency limits.
order: 6
section: capabilities
---

# Peers

A peer is a coding-agent harness running outside oir (ACP only for now): it has its own loop, context, tools, and model. The main agent delegates to it like a colleague through three tools — `peer_prompt`, `peer_steer`, and `peer_kill` — called from a codemode script as `tools.peer_prompt({...})`.

When no peer template is configured, none of the three tools appear on the tool surface.

## Peer templates

Each peer is defined by a markdown template: the file stem (without `.md`) is the peer name, and the body is the peer role prompt. Templates live in the `peers/` directory of the global config dir (default `~/.config/oir/peers/`, resolved through `OIR_CONFIG_DIR` / XDG), and project templates under `<cwd>/.oir/peers/*.md` override global ones with the same name.

```markdown
---
type: acp
command: ["agy", "acp", "--dangerously-skip-permissions"]
model: gemini-helium-low
description: agycode (helium low)
env: {}
---
You are an implementation engineer. Complete the task you receive and finish with a short report.
```

Frontmatter fields:

| Field | Meaning |
| --- | --- |
| `type` | How to talk to the harness; only `acp` is supported, other values are errors |
| `command` | Harness launch argv (required, must not be empty) |
| `model` | Model id (optional), applied on connect in whatever way the harness supports |
| `effort` / `mode` | Effort / session mode (optional), applied only when the harness exposes matching config options |
| `description` | One-line summary (required); shown by `oir peers` and the tool description |
| `env` | Extra environment for the child process (map, optional) |

Unknown fields (including misspellings) fail that template file: it is excluded from the tool surface, `oir peers` lists it as an error row, and `peer_prompt` naming it reports the parse error — without affecting other sessions.

The body is sent only with the first prompt of a session (role prompt + task as two messages); later prompts send only the task.

## The three tools

| Tool | Fields | What it does |
| --- | --- | --- |
| `peer_prompt` | `task` (required), `job_id` (optional), `peer` (required for a new job) | Without `job_id`: start a new peer job. With `job_id`: continue a finished job in the same session (context kept) |
| `peer_steer` | `task`, `job_id` (both required) | Queue extra instructions for a running job; delivered as the next prompt when the current turn settles (ack carries `fallback: true`) |
| `peer_kill` | `job_id` (required) | Cancel the job current turn (the session is retained and can continue); a no-op for idle jobs |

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

- Only `type: acp` harnesses (stdio JSON-RPC) are supported; other transports are out of scope for this version.
- `peer_steer` queues behind the current turn instead of injecting mid-turn.
- If a job child dies, the session is resumed with `session/load` when the harness supports it; otherwise the call errors and asks for a new job.
- ACP permission requests are always auto-allowed — only point templates at harnesses and working directories you trust.
