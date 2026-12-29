---

title: codemode sandbox
description: Compose tool calls with tools.<name>() in a JavaScript sandbox, print results with log(), and pass raw text with blocks.
order: 3
section: capabilities
---

# codemode sandbox

The `codemode` tool runs async JavaScript in a standalone JavaScript sandbox: one script can orchestrate all the tool calls a step needs. The model's top-level tools array only declares `codemode`; every other tool is called from inside the script.

The system prompt's `<codemode>` section lists every reachable tool on one line as `name — short description` (built-in tools, the three `agent_*` tools, the three `peer_*` tools when valid peer templates exist) and no longer inlines TS signatures; MCP tools are grouped under `- **MCP Servers**` as `mcp__<server>`. Fetch a full signature with `api.get(name)` and list tools with `api.search(...)`.

## Calling tools

- Call a tool with `tools.<name>(input)`, which returns a Promise: `tools.read({ path: "x" })`, `tools.bash({ command: "ls" })`, `tools.mcp__<server>__<tool>({ ... })`.
- Send independent calls together with `Promise.all` and `await` dependent ones in order; put everything a step needs into one script:

```ts
const [a, b] = await Promise.all([tools.read({ path: "x" }), tools.read({ path: "y" })]);
log({ a, b });
```

- Every tool call resolves to a string: the result on success, `error: …` on failure — the script keeps going; only a `throw` from the script itself fails the outer result. On an `error: ` prefix, try another way.
- Top-level `await` and `return` work; each call gets a fresh JS context, so no state carries over.
- Only the outer `codemode` result is stored in the session; inner tool results are returned to the script only.

## Looking up tools (api.get / api.search)

- `api.get("read")` returns the tool's full declaration (jsdoc + argument signature); pass several names at once with `api.get("read", "bash")`. An unknown name returns `unknown tool: <name>` plus the closest candidates.
- `api.search("mcp__slim")` lists the tools under an `mcp__<server>` prefix with short descriptions; `api.search("web search")` searches every tool's name and description by keyword (name hits first).
- Both return strings, so `return api.get("read")` shows the result in the script output. Each `ALL_TOOLS` entry has `name` / `description` / `input_schema` / `signature` (`signature` is the declaration text `api.get` returns), so you can also iterate it directly.

## Output

Use `log(...values)` to show results: each key becomes an XML tag, nested objects nest, arrays repeat `<item>`. A returned value is also logged; with no output the result is `(no output: use log(...) to show results)`.

## Raw text blocks

To put a large chunk of raw text (a prompt, markdown, …) into a script, wrap it in own-line `// __block.<name>` and `// __end__` markers:

```ts
// __block.notes
line one
line two
// __end__
await tools.write({ path: "notes.md", content: blocks.notes.text });
```

The raw lines never enter the script; they are written to a temp file instead. Use `blocks.<name>.text` for the text and `blocks.<name>.path` for the file path.

## System prompt assembly order

The root session's system prompt is assembled in this order: `base` → `<codemode>` → `append_system_prompt*` → `<project_context>` → `<cwd>` (`append_system_prompt*` is root-only; `<project_context>` loads the global config-dir context file before cwd and ancestor context files; `<cwd>` goes last). For subagent assembly see [Subagents](/docs/subagents/).

## Subagents and background jobs

- `tools.agent_prompt({ task, preset, workdir?, timeout_ms? })` (`preset` is required to start a new job, omitted when continuing via `job_id`; optional `timeout_ms` settles cancelled/outcome=timeout on expiry) returns an ack with a `job_id` immediately; jobs run concurrently in the background (capped by `subagent_max_parallel`, default 20) and reports arrive later as new messages in the parent session. Launch a batch at once with `Promise.all`. `tools.agent_steer({ job_id, task })` sends instructions and `tools.agent_kill({ job_id })` cancels — kill also recursively kills the jobs it owns and discards queued steer and stale pending results (queued steers never run afterwards), while the parent receives one cancelled report; see [Subagents](/docs/subagents/).
- `tools.peer_prompt({ task, job_id?, peer?, workdir?, timeout_ms? })` (optional `timeout_ms` cancels the current turn and emits one terminal `outcome=timeout` report) returns an ack with a `job_id` immediately; peer jobs run in the background (independent `peer_max_parallel` slots, default 10; immediate error when full instead of queueing) and deliver `<peer-result job-id="…">` (`status` / `report` / `transcript_path` / `usage`) at a later step boundary. `tools.peer_steer({ task, job_id })` reaches a running peer as a second `session/prompt` on the same session (no `fallback` when it reached the running round; a job that is not running yet queues behind the current turn with `fallback: true`); `tools.peer_kill({ job_id })` cancels the current turn, recursively kills the jobs it owns, and discards queued steer and stale pending results (queued steers never run afterwards), while the parent receives one cancelled report. See [Peers](/docs/peers/).
- `tools.bash` waits synchronously for up to 30 seconds, then turns into a background job if still running; you can also pass `background: true` directly. A finished background job wakes the session with `<bash-result job-id="…">` — do not poll; see [Built-in tools](/docs/tools/).

## Limits

The sandbox has a 64 MiB heap and no wall-clock limit; the interpreter responds to cancellation between bytecodes.
