---

title: 子 agent
description: agent 工具、内置 worker 类型、fresh/fork、worktree、background 与并行/深度限制。
order: 7
section: capabilities
---

# 子 agent

`agent` 工具把自包含的任务委派给子 agent：子 agent 只看到任务（或按 `fork` 看到父对话），只回传一份最终报告。它不在顶层 tools 数组声明，只出现在 system prompt 的 `<codemode>` 段中，并通过脚本 `tools.agent(input)` 调用。

## 调用形态

输入必填 `task`，可选 `description`（3–6 个词，缺省取 task 首行前 60 字符）、`context`（`fresh` / `fork`）、`background`、`isolation`（`none` / `worktree`）与 `output_schema`；没有 `profile` / `type` 字段（旧输入里带的 `type` 会被忽略，一律按 `worker` 处理）。

- **fresh**：子会话只拿到任务本身（默认）。
- **fork**：把父会话到派生当前 assistant turn 为止的整段历史作为子会话起点；需要父会话存在 assistant 事件。
- **background**（默认 `true`，OIR-94）：子 agent 先入队，不阻塞当前 step，调用立即返回 ack；step 边界按并行上限（FIFO）启动排队任务，完成后把报告以 `agent_report` 事件追加到父会话。
- **worktree**：在数据目录下的 `worktrees/<repo>/<child_id>` 用 `git worktree add -q -b oir/<child_id> <path> <HEAD>` 创建隔离工作区，子 agent 的 cwd 指向该 worktree（数据目录位置见 [配置目录与 Schema](/zh/docs/config-location/)）。
- 显式 `background: false` 的前台子 agent 在当前 Turn 循环里递归运行，只把最终报告作为本次 `agent` 调用的结果回传父 Turn。
- **在 codemode 里调用**：脚本里 `await tools.agent(input)` 返回 Promise，可用 `Promise.all` 并发；并发受 `subagent_max_parallel` 限制（超限 FIFO 排队），等待子 agent 的时间不消耗脚本墙钟预算（默认无墙钟上限；设置时限时会把等待时长加回 deadline）。

## 内置 worker

只有一个内置类型 `worker`（自定义 profile 未实现）：

| 类型     | 工具                                             | max_steps | 默认 context |
| -------- | ------------------------------------------------ | --------- | ------------ |
| `worker` | 继承父 base + worker codemode 段（无 agent/MCP） | 50        | `fresh`      |

- `worker` 不派生子 agent，没有自己的 profile body；它的提示词是共享的 base system prompt + worker 自己的 `<codemode>` 段（内建工具去掉 agent、无 MCP），不含 root 专属的 `<rules>` / `<project_context>` / `<cwd>`，只有本次调用带 `output_schema` 时才再追加 JSON 指令。配置键 `append_system_prompt` / `append_system_prompt_file` 只追加到 root 会话的 system prompt，不会透传给子 agent（见 [配置指南](/zh/docs/configuration/#追加-system-prompt)）。
- 父子会话顶层都只声明 `codemode`；worker 的 `<codemode>` 段不含 agent 与 MCP 工具；`worktree` 子 agent 的 cwd 切换到该 worktree 路径。

## 报告落盘

- 每次子 agent 结束（前台或后台）都会把最终报告写到系统临时目录下 `oir/agent-<8位hex>-report.md`；空报告或写盘失败时路径为空串，不影响 turn。
- 后台 `agent_report` 事件的 payload 带 `path` 字段；父会话渲染的 `[agent … · status · id …]` 头之后会多一行 `report: <path>`（路径为空则不加）。
- 根会话 `-p` 一轮结束时同样把最终 assistant 文本写盘，JSON 结果对象的 `report_path` 给出该路径；纯文本模式输出不变。

## 配置与限制

- `subagents`：`on`（默认）/ `explicit` / `off`，也接受布尔值（true=on，false=off）；`explicit` 当前行为与 `on` 相同（尚未加限制或提示）；`off` 禁止派生，直接报错。
- `subagent_max_parallel` 默认 20，`subagent_max_depth` 默认 1；深度从根 0 起算，达到 `max_depth` 即拒绝派生。
- 子会话以父会话、spawn 事件与 agent 字段关联父 Turn；直接 `agent` 调用还会记录 `agent_spawn` / `agent_report` 事件，codemode 脚本内层调用不写外层 `agent_spawn`（见 [会话与事件存储](/zh/docs/sessions/)）。
