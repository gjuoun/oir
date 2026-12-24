---

title: codemode 沙箱
description: rquickjs 沙箱、64 MiB 堆 / 60 s 墙钟、tools 调用与权限 gate。
order: 6
section: capabilities
---

# codemode 沙箱

`codemode` 工具在 rquickjs（quickjs-ng）沙箱里运行 async JavaScript，把多次工具调用编排在一个 step 内完成。

## 执行模型

- `crates/oir/src/kernel/codemode/mod.rs` 的 `execute` 每次调用都新建一个 `Runtime` 与 `Context`，调用之间不保留 JS 状态。
- 脚本作为 async IIFE 执行，因此 top-level `await` 与 `return` 可用；微任务由 `Promise::finish` 跑完。
- `crates/oir/src/kernel/codemode/support.rs` 提供 prelude：`console`（映射到日志）、`text(v)`、`ALL_TOOLS`（所有已注册工具的 `{name, description}`）以及 `tools` 代理。

## 调用工具

- 脚本里用 `tools.<name>(input)` 或 `tools.call(name, input)` 逐个调用工具，两者都经宿主桥分发。
- 外层 `codemode` 调用按 `ToolClass::Meta` 过 gate；脚本内每次 `tools.<name>` 调用都单独走 `dispatch::execute_tool_use` 再过一次 gate。
- codemode 不能递归调用自己；`then` 也不是合法工具名（会抛错）。
- 只有外层的 `tool_result` 写入事件 store，内层工具结果只回传给脚本。

## 限额与输出

- 默认堆 64 MiB（`DEFAULT_MEMORY_LIMIT_BYTES`）、墙钟 60 s（`DEFAULT_TIMEOUT_MS`），见 `crates/oir/src/kernel/codemode/limits.rs`；解释器在字节码之间响应 `CancellationToken`，桥在每次内层调用前后检查 deadline/cancel。
- 输出先打印每行 `console` 日志，再打印 `→ ` 前缀的 `text()` / 返回值行；末尾固定一行 `[codemode: N tool call(s), heap X KiB]`。

来源：`crates/oir/src/kernel/codemode/exec.rs`、`crates/oir/src/tools/specs.rs` 与 `docs/architecture.md`。
