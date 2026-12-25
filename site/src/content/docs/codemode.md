---

title: codemode 沙箱
description: 独立 JavaScript 沙箱、64 MiB 堆 / 60 s 墙钟、tools 调用与权限 gate。
order: 6
section: capabilities
---

# codemode 沙箱

`codemode` 工具在独立的 JavaScript 沙箱里运行 async JavaScript，把多次工具调用编排在一个 step 内完成。

## 执行模型

- 每次调用都新建一个 JavaScript 运行时与上下文，调用之间不保留 JS 状态。
- 脚本作为 async IIFE 执行，因此 top-level `await` 与 `return` 可用；微任务会在返回前跑完。
- prelude 提供 `console`（映射到日志）、`text(v)`、所有已注册工具的 `{name, description}` 列表以及 `tools` 代理。

## 调用工具

- 脚本里用 `tools.<name>(input)` 或 `tools.call(name, input)` 逐个调用工具，两者都经宿主桥分发。
- 外层 `codemode` 调用先过一次权限 gate；脚本内每次 `tools.<name>` 调用都单独再走一次权限 gate。
- codemode 不能递归调用自己；`then` 也不是合法工具名（会抛错）。
- 只有外层的工具结果写入事件存储，内层工具结果只回传给脚本。

## 并行调用子 agent

- `tools.agent(input)` 返回 Promise，可以直接 `await`，也可以用 `await Promise.all(items.map(i => tools.agent({ task: ... })))` 同时派多个子 agent；`tools.call("agent", input)` 走同一条异步路径。
- 普通工具（read/write/edit/bash/process）仍是同步快路径；脚本形状不变。
- 并发受 `subagent_max_parallel` 限制，超出的调用按先进先出排队等待而不是被拒绝。
- 等待子 agent 的时间不消耗脚本的 60 秒预算；脚本自己的 CPU 死循环仍按剩余预算超时。
- 子 agent 的会话事件与父会话隔离：父会话只拿到外层 `codemode` 的结果，子 agent 的最终报告只回传给脚本；脚本自行决定如何聚合或写入文件。
- `background: true` 立即返回启动回执，报告在子 agent 完成后作为下一条消息到达。
- 权限检查、深度限制、`fork`、`worktree` 与 `output_schema` 的语义与直接调用 `agent` 相同；`subagents: "off"` 时脚本会拿到可捕获的错误。

## 限额与输出

- 默认堆 64 MiB、墙钟 60 s；解释器在字节码之间响应取消，桥在每次内层调用前后检查 deadline 与取消信号。
- 输出先打印每行 `console` 日志，再打印 `→ ` 前缀的 `text()` / 返回值行；末尾固定一行 `[codemode: N tool call(s), heap X KiB]`。
