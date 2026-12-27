---
title: 子 agent
description: agent_prompt/agent_steer/agent_kill 三个工具、模板（内置 worker + agents/*.md）、新起/steer/续跑/kill、fresh/fork、background 与并行/深度限制。
order: 7
section: capabilities
---

# 子 agent

三个平级工具负责子 agent：`agent_prompt` 新起或续跑 subagent job，`agent_steer` 给运行中/排队中的 job 发指令，`agent_kill` 取消 job 的当前 turn。新起的 subagent job 只看到任务（或按 `fork` 看到父对话），只回传一份最终报告。它们不在顶层 tools 数组声明，只出现在 system prompt 的 `<codemode>` 段中，并通过脚本 `tools.agent_prompt(input)`（等）调用。`agent_prompt` 的描述（同时渲染为 system prompt types 块里的 JSDoc）会列出全部可用 preset——内置 `worker` 加 `agents/*.md` 模板——每个一行写清名字 + description，像 opencode 的 Task 工具。

## 调用形态：三个平级工具

`agent_prompt` 字段：`task`（必填）、`job_id`（可选）、`preset`（模板名；不填 = `worker`，填了 = 模板文件名去 `.md`；只在新起 job 时有效，带 `job_id` 时忽略）、`context`（`fresh` / `fork`；只在新起时有效）。`agent_steer` 字段：`task` + `job_id`（均必填）。`agent_kill` 字段：`job_id`（必填）。没有 `background`、`description` 参数：job 始终后台运行。术语统一：**session** 是主 Agent；**job** 是 subagent job（background job / ACP job），其 id 一律叫 `job_id`。没有 `profile` 字段；旧输入里的 `type` 会被忽略，`preset` 按模板名精确匹配。旧的单个 `agent` 工具名只保留为解析别名（由其 `action` 字段决定动词），不出现在任何 schema 里。

- **agent_prompt（不带 job_id → 新起）**：起一个新的 subagent job。`fresh` 只拿到任务本身（默认）；`fork` 把主 Agent 会话到派生当前 assistant turn 为止的整段历史作为起点，需要父会话存在 assistant 事件。job 始终后台运行（OIR-94；没有前台模式，也没有 `background` 参数）：job 先入队，调用立即返回带 job_id 的 ack，step 边界按并行上限（FIFO）启动，报告以 `agent_report` 事件在后续父消息中送达。在 codemode 里 `await tools.agent_prompt(input)` 返回 Promise，可用 `Promise.all` 并发；每个调用立即 resolve 为该 job 的 ack。
- **agent_prompt（带 job_id → 续跑）**：job 已结束 → 同一 subagent job session 再跑一轮，context 保留（`preset` / `context` 忽略）；job 还在运行/排队中 → 报错并提示用 `agent_steer`；job 不存在或不是本会话的 job → `error: unknown job "…"`。
- **agent_steer（带 job_id）**：job 运行中或排队中 → `task` 作为指令在下一步边界注入（排队中的 job 以 steer 事件记在 job 会话上、启动时可见）；job 已结束（idle）→ 报错并提示用 `agent_prompt` 续跑；缺 `job_id` 或 `task` 也报错。
- **agent_kill（带 job_id）**：终止 job 当前 turn，报告 `status` 为 `cancelled`（排队中的 job 被摘除并同样以 cancelled 报告）；已 idle 的 job 幂等返回 already idle；之后仍可用 `agent_prompt` 续跑。未知 job 同样报 `error: unknown job "…"`。

ack 文本与 `agent_spawn` / `agent_report` payload 都带 `job_id`，供后续 `agent_prompt` / `agent_steer` / `agent_kill` 调用引用；payload 的 `description` 字段是该 preset 模板的 description（或空串）。job_id 与 root session id 同格式：`s_` + 6 个 base36 随机字符（共 8 字符，生成时查库查重）。

## 模板

subagent job 的类型由 **preset**（模板）决定，是带 frontmatter 的 markdown 文件（opencode 风格）：

- 位置：全局 `<配置目录>/agents/*.md`（配置目录即 `OIR_CONFIG_DIR`，缺省 `$XDG_CONFIG_HOME/oir` 或 `~/.config/oir`）与项目 `<cwd>/.oir/agents/*.md`；同名时项目模板覆盖全局模板（包括内置 `worker`）。
- preset 名 = 文件名去掉 `.md`；文件体就是该 subagent job 的 system prompt，追加在继承自主 Agent（session）的 base prompt 之后。
- frontmatter 字段：`description`（必填，一行简介，进 preset 列表）、`model`（可选，缺省继承父会话模型）、`effort`（可选，缺省继承当前 turn 的 effort）、`context`（`fresh` / `fork`，默认 `fresh`）。旧 `background` 键会被忽略（job 始终后台运行）；`context` 只在调用时未显式给值时用模板默认。
- 解析失败（缺 description、context 非法等）或读不到的文件被跳过，不影响其他模板与 turn。

示例（`.oir/agents/finder.md`）：

    ---
    description: 只找证据、不改文件的搜索子 agent
    effort: low
    ---
    你只负责搜索并报告证据（路径、行号、命令输出），不要编辑任何文件。

## 内置 worker，不可禁用

- 默认提供内置 preset `worker`（body 为 pi-headless worker soul：第一步先读 prompt 点名的 skill，再按其步骤执行；继承父 base 与工具，只做被派的任务，不再派生 subagent job）。subagent job 不再派生 job。内置 worker 始终可用，无法通过配置关闭（见[配置指南](/zh/docs/configuration/)）；同名文件模板（如 `agents/worker.md`）可覆盖它。
- 旧的内置 `general` / `explore` 类型已删除：不在模板注册表、不在 preset 列表、也不在 agent 工具 schema 里；旧输入的 `type: "general"` / `type: "explore"` 被忽略并落到默认 `worker`（`preset` 仍按模板名精确匹配）。
- 三个 agent 工具只在当前 turn 无权派生新 job 时（例如已达到深度上限）不出现：不在 codemode 可达集与声明类型、也不在 prompt 的 `<codemode>` 段。

## 报告落盘

- 每次 subagent job 结束（完成或被 kill）都会把最终报告写到系统临时目录下 `oir/agent-<8位hex>-report.md`；空报告或写盘失败时路径为空串，不影响 turn。kill 的报告正文为取消说明。
- 后台 `agent_report` 事件的 payload 带 `path` 字段；父会话渲染的 `[subagent job … · status · job_id …]` 头之后会多一行 `report: <path>`（路径为空则不加）。
- 根会话 `-p` 一轮结束时为 JSON/stream-json 结果把最终 assistant 文本写盘，JSON 结果对象的 `report_path` 给出该路径；纯文本模式输出不变且不写报告文件。

## 配置与限制

- `subagents`：`on`（默认）/ `explicit`，也接受布尔值 true=on；`false` 或 `"off"` 报配置错误（`subagents cannot be disabled: the worker subagent is always available`）；`explicit` 当前行为与 `on` 相同。
- 内置 `worker` 模板始终存在，不可关闭；同名文件模板可覆盖它。
- `subagent_max_parallel` 默认 20，`subagent_max_depth` 默认 1；深度从根 0 起算，达到 `max_depth` 即拒绝新建 job（带 job_id 的 prompt 续跑、steer 与 kill 不分配新会话，不受深度限制，）。
- job 会话以父会话（主 Agent session）、spawn 事件与 preset 字段关联父 Turn（preset 字段即模板名）；直接 `agent_prompt` 调用记录 `agent_spawn` / `agent_report` 事件，codemode 脚本内层调用不写外层 `agent_spawn`（见 [会话与事件存储](/zh/docs/sessions/)）。
