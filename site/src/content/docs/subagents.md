---

title: 子 agent
description: agent_prompt / agent_steer / agent_kill 三个工具、preset 模板（内置 worker 与 agents/*.md）与并行/深度限制。
order: 4
section: capabilities
---

# 子 agent

三个工具把活派给子 agent（subagent job）：`agent_prompt` 新起或续跑一个 job，`agent_steer` 给运行中的 job 发指令，`agent_kill` 取消 job 的当前 turn。和本地工具一样，它们在 codemode 脚本里用 `tools.agent_prompt({...})` 调用。

## 三个工具

| 工具           | 字段                                                                                                           | 作用                                                                          |
| -------------- | -------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `agent_prompt` | `task`（必填）、`job_id`（可选）、`preset`（可选，默认 `worker`）、`context`（`fresh` / `fork`，默认 `fresh`） | 不带 `job_id` 新起一个 job；带 `job_id` 给已结束的 job 再派一轮（保留上下文） |
| `agent_steer`  | `task`、`job_id`（都必填）                                                                                     | 给运行中或排队中的 job 追加指令                                               |
| `agent_kill`   | `job_id`（必填）                                                                                               | 取消 job 的当前 turn；之后仍可用 `agent_prompt` 续跑                          |

- 新起的 job 始终在后台运行：调用立即返回带 `job_id` 的 ack，报告在 job 完成后作为父会话的一条消息到达。用 `Promise.all` 可以一次派多个。
- `context: fresh`（默认）只给子 agent 任务本身；`fork` 把父会话到派生时为止的历史一起带过去。
- 带 `job_id` 续跑正在运行或排队的 job 会报错，改用 `agent_steer`。
- 子 agent 继承父会话的 MCP 工具（`mcp__*`）、`<cwd>` 与 `<project_context>`（`AGENTS.md` 等），不继承 root-only 的 append system prompt；它的 system prompt 里带 `<active_agent name="<preset>"/>` 标记。

## preset 模板

job 的行为由 **preset**（模板）决定：一个带 frontmatter 的 markdown 文件，文件名去掉 `.md` 就是 preset 名，正文就是子 agent 的 system prompt。

- 位置：全局 `<配置目录>/agents/*.md` 与项目 `<cwd>/.oir/agents/*.md`（同名时项目覆盖全局，包括内置的 `worker`）。
- frontmatter：`description`（必填，一行简介，会列在 `agent_prompt` 的可用 preset 里）、`model`（可选，默认继承父会话）、`effort`（可选，默认继承父 turn）、`context`（`fresh` / `fork`，默认 `fresh`）、`tools`（可选，内层工具白名单，如 `[codemode, read, bash]`；写 builtin 工具名或 `mcp__<server>__<tool>` 名，不写则不限；展示与执行两层都按它过滤）。

示例（`.oir/agents/finder.md`）：

    ---
    description: 只找证据、不改文件的搜索子 agent
    effort: low
    ---
    你只负责搜索并报告证据（路径、行号、命令输出），不要编辑任何文件。

## 内置 worker

默认提供一个内置 preset `worker`：一个中性、通用的 worker——继承主 agent 的工具和权限，在隔离 context 里完成被派的任务（遵循任务指令、自主用工具，结束时给简短报告）。它始终可用，不能用配置关闭；同名文件模板可以覆盖它。

## 限制与报告

- `subagent_max_parallel` 默认 20（同一批排队的后台 job 按该上限并发跑），`subagent_max_depth` 默认 1；子 agent 不能再派子 agent（深度只对根会话有效：`0` 表示不许新起）。
- 每个 job 正常结束时，最终报告写到临时目录的 `oir/agent-<hex>-report.md`，父会话的消息头里带 `report: <路径>`；根会话在 `json` / `stream-json` 结果的 `report_path` 里也给出该路径。
