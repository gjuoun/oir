---

title: codemode sandbox
description: Compose tool calls with tools.<name>() in a JavaScript sandbox, print results with log(), and pass raw text with blocks.
order: 3
section: capabilities
---

# codemode sandbox

The `codemode` tool runs async JavaScript in a standalone JavaScript sandbox: one script can orchestrate all the tool calls a step needs. The model's top-level tools array only declares `codemode`; every other tool is called from inside the script.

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
- Both return strings, so `return api.get("read")` shows the result in the script output. `api.get` and `api.search` query the active callable tools' specifications directly (filtered built-ins, agent/peer and MCP tools per runtime availability), returning full JSDoc signatures and short descriptions without an injected global tool list.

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

## Subagents and background jobs

- `tools.agent_prompt({...})` returns an ack with `job_id` at once. The report arrives later as a new message. Use `Promise.all` to start a batch. See [Subagents](/docs/subagents/).
- `tools.peer_prompt({...})` works the same way. See [Peers](/docs/peers/).
- A background `tools.bash` job wakes the session with `<bash-result>` when it finishes. Do not poll. See [Built-in tools](/docs/tools/).
