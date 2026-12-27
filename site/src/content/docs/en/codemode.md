---

title: codemode sandbox
description: The standalone JavaScript sandbox, 64 MiB heap, no wall-clock limit, and tools calls.
order: 6
section: capabilities
---

# codemode sandbox

The `codemode` tool runs async JavaScript in a standalone JavaScript sandbox, orchestrating multiple tool calls inside a single step. The kernel is always codemode-only: every model request declares only `codemode` at the top level, with no config switch and no classic top-level tools surface.

## codemode-only and the `<codemode>` section

- Only `codemode` is declared at the top level; other tools appear only in the system prompt's `<codemode>` section and in script calls `tools.<name>(args)`.
- The kernel injects the `<codemode>` section dynamically on every turn; the root system prompt order is base → `<rules>` (five rules: Promise.all batching, verify narrowly and run the full gate once at the end, long commands in the background without sleep-polling, concise replies, show file paths) → `<codemode>` section → `append_system_prompt` (root only, when non-empty) → `<project_context>` (root only, when context files exist; file rules are in [Config location and schema](/docs/config-location/)) → `<cwd>` (absolute working directory, last because it may change), with `<rules>`, `<project_context>` and `<cwd>` root-only; the sections are byte-stable within a session, so the prompt cache prefix is undisturbed.
- The section no longer has per-tool `### name` sections: after the prose head (which holds two `ts` example fences, Batching and Raw text blocks) there is one trailing `ts` types block (3 `ts` fences total), declaring `declare const blocks: ...`, `declare function log(...values: unknown[]): void;`, and a single `declare const tools: { ... }`. Each tool member has a single-line JSDoc comment above it (`/** <description> */`), and every argument field carries a trailing single-line `// <description>` aligned in columns within its object; return types are uniformly `Promise<string>` (no `ToolResult` / `JsonValue` aliases). Argument types render recursively from each schema (depth 3; deeper levels, `$ref` and `allOf` become `any`). Required fields come first in array order, optional fields follow alphabetically; arrays render as `Array<T>` and enums as literal unions; a non-object schema becomes `args: object`. Tools normally take one object argument: `tools.read({ path })`; when the schema has exactly one required string field, any non-object input is wrapped into an object with that field (e.g. `tools.read("a.txt")`; non-string values are then rejected by the tool's own validator), while other tools return an error string naming the expected shape for non-object inputs.
- The section has a 16,000-byte budget; once spent, remaining tools collapse into one `Signatures omitted for length: <name>, ...` line so their names stay visible, and they get no entry in the types block.
- Both the section preamble and the `codemode` tool description state the batching rule: run independent calls with `Promise.all`; the preamble also states the Waiting / Long commands rules: a background job's completion or kill wakes you with a `<bash-result job-id="…">` message (end your turn instead of using `sleep` to wait), and anything expected to take more than a few seconds (builds, tests, clippy, repo gates, linters, installs) belongs in `background: true`.

## Execution model

- Every call creates a fresh JavaScript context (the runtime is reused across calls); no JS state is kept between calls.
- The script runs as an async IIFE, so top-level `await` and `return` are available; microtasks are drained before returning.
- The prelude provides `log(...values)` (structured XML output), an initial `ALL_TOOLS`, and the `tools` proxy; before each execution the kernel injects `ALL_TOOLS` with this run's reachable set (builtins + MCP, each `{name, description, input_schema}`).

## Calling tools

- Scripts call tools with `tools.<name>(input)`; the call returns a Promise and dispatches through the host bridge. One script per phase: put every independent call known at this step in that one script — do not write one script per call: `const [a, b] = await Promise.all([tools.read({ path: "x" }), tools.read({ path: "y" })]); log({ a, b });` Chain dependent calls inside the script instead of ending the turn to inspect intermediates.
- Every tool call resolves to a string: the result on success, `error: …` on failure, and the script keeps running (unlike pi, which still throws), so `Promise.all([success, failure])` yields a string for both; only the script's own `throw` fails the outer result. On seeing an `error: ` prefix, change approach instead of treating the failure string as a successful result.
- The reachable set is every tool in the session: builtins read/media_read/write/edit/bash/process/agent_prompt/agent_steer/agent_kill plus MCP wire names (`mcp__<server>__<tool>`); when the current turn may not spawn a new job (depth limit reached), all three agent tools are omitted from both the section and the reachable set. `tools.media_read({path, query?})` looks at an image and answers: the image goes out with one fresh model request and the tool returns that model's text answer; the dedicated model comes from the `media_read` config key (see [Configuration](/docs/configuration/)).
- MCP tools are callable only from scripts (e.g. `await tools.mcp__<server>__<tool>({ ... })`), through the same supervisor as a direct MCP call; they are not top-level declared but appear in the `<codemode>` section and `ALL_TOOLS`.
- Every inner `tools.<name>` call dispatches directly (no permission gate); `before_tool` / `after_tool` hooks still intervene for builtins (MCP, the agent tools and the outer codemode call do not go through these two events).
- codemode cannot call itself recursively; `then` is not a valid tool name either: `tools.then` is `undefined` (so Promise does not treat `tools` as a thenable), and calling it throws a JS TypeError rather than returning a tool result.
- Only the outer tool result is written to the event store; inner tool results are returned to the script only.
- A blocking `tools.bash` call waits at most a fixed 30 s (no config override, no per-call `timeout_ms` parameter; known-long commands — cargo test/build/check/clippy, scripts/check.sh, feature-gate — get a 5 s foreground probe): if it is still running at the cap it is softly cut over to a background job (notify=true, owner=the session) and returns `[job <id> pid <n>]` plus `Still running after <timeout_ms> ms — moved to background; its completion arrives as a <bash-result job-id="…"> message; DO NOT POLL.` (`30000 ms` generally, `5000 ms` for the 5 s probe); the process keeps running and its output keeps being captured, and the process group is no longer killed. For long tasks you can also call `tools.bash({ command, background: true })` directly to get `[job <id> pid <n>]` at once; `notify` defaults to true and `notify: false` keeps servers and watchers silent (neither wakes nor waits for the session); completion or kill arrives as a `<bash-result job-id="…">` — even when the model has ended its turn, the session waits for the job to finish and then continues, DO NOT POLL; `tools.process({ action: "status" | "kill", job_id })` is only for a one-off status check or kill; each session keeps the last 10 tool calls in order (`status`/`list` are polls, while `kill`, other tools and the outer `codemode` call are non-polls), and when the window holds 3 consecutive polls and the session currently has a running `notify: true` background job the poll limit triggers: the 3rd `status`/`list` call still succeeds and the turn is cut off at batch end (waiting for that notify job to finish and injecting `<bash-result job-id="…">`, or ending with `poll_limit` if no running notify job remains; a 4th `status`/`list` in the same batch returns `error: poll limit reached (3 consecutive process status calls) — end your turn; the completion arrives as a <bash-result job-id="…"> message`; without a running `notify: true` background job it never triggers, and reading a completed job's output is legitimate); the window resets at turn start and whenever a `<bash-result job-id="…">` is injected; when the job is still running, the status text ends with `[job still running — DO NOT POLL; end your turn and the completion arrives as a <bash-result job-id="…"> message]` (not added for completed or killed). A foreground `sleep` is a pure wait: a call whose command starts with `sleep <n>` (n ≥ 2 s or an unparsable argument) without `background: true` immediately returns `error: foreground sleep is not allowed — end your turn; the harness resumes you when the background job completes …` and never takes the 30 s blocking slot (short `sleep 0.1` loops and background sleeps still pass).

## Raw text blocks

- Wrap raw text between own-line `// __block.<name>` and `// __end__` markers: the block (markers included) is removed from the script, its raw lines are written to `<temp_dir>/jun-blocks-<session>/<name>`, and the script gets a `const blocks = { <name>: { name, text, path } };` global at the top.
- Read the file path from `blocks.<name>.path` (e.g. to hand to `tools.read` / `tools.bash`); a repeated name keeps the later text and prefixes the output with a `[blocks] block "<name>" declared twice — later wins` warning.
- An open marker with no `__end__` stays in the script untouched (no error); block names are `[A-Za-z_][A-Za-z0-9_.-]*`; `<session>` is the session id (or `default`), with any character outside `[A-Za-z0-9_.-]` replaced by `_`.

For example:

```ts
// __block.notes
line one
line two
// __end__
await tools.write({ path: "notes.md", content: blocks.notes.text });
```

## Parallel subagents

- `tools.agent_prompt(input)` returns a Promise you can `await` directly, or fan out with `await Promise.all(items.map(i => tools.agent_prompt({ task: ... })))`.
- Ordinary tools (read/write/edit/bash/process) and MCP tools also return Promises, orchestrated uniformly with `await` or `Promise.all`.
- Spawn-preparation slots are bounded by `subagent_max_parallel` (calls beyond the limit wait in FIFO order instead of being rejected), and `drain_background` then runs queued jobs sequentially in FIFO order at the step boundary or turn end (at most `subagent_max_parallel` per drain).
- `tools.agent_prompt(...)` never waits: jobs are always queued to run in the background, the call resolves with the job ack at once, and the report arrives later as a message in the main agent's session. A CPU-bound loop in the script itself still times out on the script budget.
- The job runs detached from the script: the parent session gets the outer `codemode` result plus a later `agent_report`; no `agent_spawn` event is written for inner `agent_prompt` calls.
- `tools.agent_steer({ job_id, task })` steers a running/queued job and `tools.agent_kill({ job_id })` cancels its current turn.
- Depth limits and `fork` keep the same semantics as calling `agent_prompt` directly; at the depth limit the script gets an `error: …` string (no throw; the script continues).

## Limits and output

- Default heap 64 MiB, no wall-clock limit (`Limits.timeout_ms` defaults to `None`; `Some(ms)` restores the deadline and interrupt behaviour); the interpreter responds to cancellation between bytecodes, and the bridge checks the deadline (when set) and cancellation before and after every inner call.
- Output is the `<log>` XML blocks from `log(..)` (one tag per key, nested objects nest, arrays repeat `<item>`, values XML-escaped); a returned value is logged too; `console.*` output is appended after the log blocks as plain text; with no output at all it returns `(no output: use log(...) to show results)`. Every tool call (including `tools.media_read`) resolves to a string; results no longer carry image blocks.
