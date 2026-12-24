---

title: codemode sandbox
description: The rquickjs sandbox, 64 MiB heap / 60 s wall clock, tools calls and the permission gate.
order: 6
section: capabilities
---

# codemode sandbox

The `codemode` tool runs async JavaScript in an rquickjs (quickjs-ng) sandbox, orchestrating multiple tool calls inside a single step.

## Execution model

- `execute` in `crates/oir/src/kernel/codemode/mod.rs` creates a new `Runtime` and `Context` on every call; no JS state is kept between calls.
- The script runs as an async IIFE, so top-level `await` and `return` are available; microtasks are drained by `Promise::finish`.
- `crates/oir/src/kernel/codemode/support.rs` provides the prelude: `console` (mapped to logging), `text(v)`, `ALL_TOOLS` (the `{name, description}` of every registered tool) and the `tools` proxy.

## Calling tools

- Scripts call tools one by one with `tools.<name>(input)` or `tools.call(name, input)`, both dispatched through the host bridge.
- The outer `codemode` call passes the gate as `ToolClass::Meta`; every inner `tools.<name>` call goes through `dispatch::execute_tool_use` and passes the gate again individually.
- codemode cannot call itself recursively; `then` is not a valid tool name either (it throws).
- Only the outer `tool_result` is written to the event store; inner tool results are returned to the script only.

## Limits and output

- Default heap 64 MiB (`DEFAULT_MEMORY_LIMIT_BYTES`), wall clock 60 s (`DEFAULT_TIMEOUT_MS`), see `crates/oir/src/kernel/codemode/limits.rs`; the interpreter checks `CancellationToken` between bytecodes, and the bridge checks deadline/cancel before and after every inner call.
- Output prints `console` log lines first, then `text()` / return lines prefixed with `→ `; the final line is always `[codemode: N tool call(s), heap X KiB]`.

Sources: `crates/oir/src/kernel/codemode/exec.rs`, `crates/oir/src/tools/specs.rs` and `docs/architecture.md`.
