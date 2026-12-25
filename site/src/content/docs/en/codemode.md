---

title: codemode sandbox
description: The standalone JavaScript sandbox, 64 MiB heap / 60 s wall clock, tools calls and the permission gate.
order: 6
section: capabilities
---

# codemode sandbox

The `codemode` tool runs async JavaScript in a standalone JavaScript sandbox, orchestrating multiple tool calls inside a single step.

## Execution model

- Every call creates a fresh JavaScript runtime and context; no JS state is kept between calls.
- The script runs as an async IIFE, so top-level `await` and `return` are available; microtasks are drained before returning.
- The prelude provides `console` (mapped to logging), `text(v)`, the `{name, description}` list of every registered tool, and the `tools` proxy.

## Calling tools

- Scripts call tools one by one with `tools.<name>(input)` or `tools.call(name, input)`, both dispatched through the host bridge.
- The outer `codemode` call passes the permission gate first; every inner `tools.<name>` call goes through the permission gate again individually.
- codemode cannot call itself recursively; `then` is not a valid tool name either (it throws).
- Only the outer tool result is written to the event store; inner tool results are returned to the script only.

## Parallel subagents

- `tools.agent(input)` returns a Promise you can `await` directly, or fan out with `await Promise.all(items.map(i => tools.agent({ task: ... })))`; `tools.call("agent", input)` takes the same async path.
- Ordinary tools (read/write/edit/bash/process) stay on the synchronous fast path; the script shape is unchanged.
- Concurrency is bounded by `subagent_max_parallel`; calls beyond the limit wait in FIFO order instead of being rejected.
- Time spent waiting on a subagent does not consume the script's 60-second budget; a CPU-bound loop in the script still times out on the remaining budget.
- Subagent session events are isolated from the parent: the parent only gets the outer `codemode` result, and the subagent's final report goes back to the script only; the script decides how to aggregate or write files.
- `background: true` returns a start acknowledgement immediately, and the report arrives later as a following message.
- Permission checks, depth limits, `fork`, `worktree` and `output_schema` keep the same semantics as calling `agent` directly; with `subagents: "off"` the script gets a catchable error.

## Limits and output

- Default heap 64 MiB, wall clock 60 s; the interpreter responds to cancellation between bytecodes, and the bridge checks the deadline and cancellation before and after every inner call.
- Output prints `console` log lines first, then `text()` / return lines prefixed with `→ `; the final line is always `[codemode: N tool call(s), heap X KiB]`.
