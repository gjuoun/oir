---

title: 内建工具
description: read、write、edit、bash 与 process 的行为，以及长输出落盘。
order: 5
section: capabilities
---

# 内建工具

模型可直接调用的本地工具是 read / write / edit / bash / process；codemode、子 agent 与 MCP 工具由 Turn 循环分发，分别见 [codemode](/docs/codemode/)、[子 agent](/docs/subagents/) 与 [MCP](/docs/mcp/)。

## 工具表

| 工具      | 行为                                                                         |
| --------- | ---------------------------------------------------------------------------- |
| `read`    | 读取文本（支持 offset/limit）或列出目录。                                    |
| `write`   | 创建或覆盖文件，自动建父目录。                                               |
| `edit`    | 精确替换文本，默认要求唯一匹配（可选 `replace_all`）。                       |
| `bash`    | 在 cwd 内执行 shell；同步返回，或 `background: true` 立即返回后台 job 句柄。 |
| `process` | 管理后台任务：`action` 取 `list` / `status` / `kill`。                       |

## 后台任务

- 后台 shell job 最多 64 个（`crates/oir/src/tools/shell/mod.rs`）；每个 job 独立进程组，stdout/stderr 合并到有界捕获，完成后回收。
- `bash` 带 `background: true` 时立即返回 `[job <id> pid <n>]` 句柄，不阻塞；`process` 的 `list` 列出 job，`status` 读取输出尾部（`tail_lines` 默认 50），`kill` 终止整个进程组。

## 长输出

本地工具输出超过 30,000 字节（`MAX_OUTPUT`）时，`crates/oir/src/tools/output.rs` 会把完整结果保存到数据目录下的文件，并返回中间截断的预览与落盘路径提示。

## 分发

`crates/oir/src/tools/specs.rs` 广告的工具面为 read / write / edit / bash / process / agent / codemode / list_mcp_resources / read_mcp_resource；其中 agent、codemode 与 MCP 工具由 `crates/oir/src/kernel/turn/tool_calls.rs` 分发，直接调用 `tools::execute` 会返回提示错误。所有工具调用在分发前经过权限 gate，见 [权限](/docs/permissions/)。
