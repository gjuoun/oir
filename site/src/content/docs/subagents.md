---
title: 子 agent
description: agent 工具、模板（内置 general + agents/*.md）、prompt/kill（新起、steer、续跑）、fresh/fork、background 与并行/深度限制。
order: 7
section: capabilities
---

# 子 agent

`agent` 工具把自包含的任务委派给子 agent：子 agent 只看到任务（或按 `fork` 看到父对话），只回传一份最终报告。它不在顶层 tools 数组声明，只出现在 system prompt 的 `<codemode>` 段中，并通过脚本 `tools.agent(input)` 调用。工具描述会列出当前可用模板（name — description），像 opencode 的 Task 工具。

## 调用形态：两个动词 prompt / kill

输入 `action` 取 `prompt`（默认）/ `kill`。解析时 `run` / `steer` / `resume` / `continue` / `start` 是 prompt 的别名、`stop` / `cancel` 是 kill 的别名，但 schema 与工具描述只列 `prompt` / `kill` 两个值。字段：`task`、`description`（3–6 个词，缺省取 task 首行前 60 字符）、`subagent`（模板名，默认 `general`；只在新起 child 时有效，带 `child` 时忽略）、`child`（已有 child 的 id，别名 `session_id` / `child_id` / `job_id`）、`context`（`fresh` / `fork`；只在新起时有效）、`background`。没有 `profile` 字段；旧输入里的 `type` 会被忽略，`subagent: "worker"` 作为别名解析为内置 `general`。

- **prompt（不带 child → 新起）**：起一个新的 child（现有行为）。`fresh` 只拿到任务本身（默认）；`fork` 把父会话到派生当前 assistant turn 为止的整段历史作为起点，需要父会话存在 assistant 事件。`background`（默认 `true`，OIR-94）：子 agent 先入队，调用立即返回带 child id 的 ack，step 边界按并行上限（FIFO）启动，报告以 `agent_report` 事件送达；显式 `background: false` 才在本次调用内等待报告。在 codemode 里 `await tools.agent(input)` 返回 Promise，可用 `Promise.all` 并发，等待不消耗脚本墙钟预算。
- **prompt（带 child → steer / continue）**：child 运行中或排队中 → **steer**：task 作为指令在下一步边界注入（排队中的 child 以 steer 事件记在 child 会话上、启动时可见）；child 已结束 → **continue**：同一 child session 再跑一轮，context 保留（`subagent` / `context` 忽略）；child 不存在或不是本会话的 child → `error: unknown child "…"`。
- **kill（带 child）**：终止 child 当前 turn，报告 `status` 为 `cancelled`（排队中的 child 被摘除并同样以 cancelled 报告）；已 idle 的 child 幂等返回 already idle；之后仍可再 prompt 续跑。未知 child 同样报 `error: unknown child "…"`。

ack 文本与 `agent_spawn` / `agent_report` payload 都带 child 的 id（payload 字段 `child`，report payload 与既有 `agent_id` 同值），供后续 prompt / kill 调用引用。child id 与 root session id 同格式：`s_` + 6 个 base36 随机字符（共 8 字符，生成时查库查重）。

## 模板

子 agent 类型由**模板**决定，是带 frontmatter 的 markdown 文件（opencode 风格）：

- 位置：全局 `<配置目录>/agents/*.md`（配置目录即 `OIR_CONFIG_DIR`，缺省 `$XDG_CONFIG_HOME/oir` 或 `~/.config/oir`）与项目 `<cwd>/.oir/agents/*.md`；同名时项目模板覆盖全局模板（包括内置 `general`）。
- 模板名 = 文件名去掉 `.md`；文件体就是该子 agent 的 system prompt，追加在继承自父会话的 base prompt 之后。
- frontmatter 字段：`description`（必填，一行简介，进工具描述列表）、`model`（可选，缺省继承父会话模型）、`effort`（可选，缺省继承当前 turn 的 effort）、`context`（`fresh` / `fork`，默认 `fresh`）、`background`（默认 `true`）。`context` / `background` 只在调用时未显式给值时用模板默认。
- 解析失败（缺 description、context 非法等）或读不到的文件被跳过，不影响其他模板与 turn。

示例（`.oir/agents/finder.md`）：

    ---
    description: 只找证据、不改文件的搜索子 agent
    effort: low
    ---
    你只负责搜索并报告证据（路径、行号、命令输出），不要编辑任何文件。

## 内置 general 与工具隐藏

- 默认提供内置模板 `general`（body 沿用此前的 worker 提示：继承父 base 与工具、只做被派的任务、不再派生子 agent）。子 agent 不派生子 agent。配置键 `subagent_general: false` 关闭它（文件模板照常加载，见[配置指南](/zh/docs/configuration/)）。
- **没有任何可用模板时**（general 被关闭且没有模板文件，或 `subagents: off`），`agent` 工具彻底不出现：不在顶层工具列表、不在 codemode 可达集与声明类型、不在 prompt 的 `<codemode>` 段。`subagents: off` 保持原语义（连带 `explicit` 的行为不变）。

## 报告落盘

- 每次子 agent 结束（前台、后台、被 kill）都会把最终报告写到系统临时目录下 `oir/agent-<8位hex>-report.md`；空报告或写盘失败时路径为空串，不影响 turn。kill 的报告正文为取消说明。
- 后台 `agent_report` 事件的 payload 带 `path` 字段；父会话渲染的 `[agent … · status · id …]` 头之后会多一行 `report: <path>`（路径为空则不加）。
- 根会话 `-p` 一轮结束时为 JSON/stream-json 结果把最终 assistant 文本写盘，JSON 结果对象的 `report_path` 给出该路径；纯文本模式输出不变且不写报告文件。

## 配置与限制

- `subagents`：`on`（默认）/ `explicit` / `off`，也接受布尔值（true=on，false=off）；`explicit` 当前行为与 `on` 相同；`off` 禁止一切 agent 动作并隐藏工具。
- `subagent_general`：布尔，默认 `true`，关闭内置 general 模板。
- `subagent_max_parallel` 默认 20，`subagent_max_depth` 默认 1；深度从根 0 起算，达到 `max_depth` 即拒绝新建 child（prompt 带 child 的 continue/steer 与 kill 不分配新会话，不受深度限制，但模板为空时工具整体隐藏）。
- 子会话以父会话、spawn 事件与 agent 字段关联父 Turn（agent 字段即模板名）；直接 `agent` 调用记录 `agent_spawn` / `agent_report` 事件，codemode 脚本内层调用不写外层 `agent_spawn`（见 [会话与事件存储](/zh/docs/sessions/)）。
