---

title: 子 agent
description: agent_prompt/agent_steer/agent_kill 三个工具、模板（内置 worker + agents/*.md）、新起/steer/续跑/kill、fresh/fork、background 与并行/深度限制。
order: 4
section: capabilities
---

# 子 agent

三个平级工具负责子 agent：`agent_prompt` 新起或续跑 subagent job，`agent_steer` 给运行中/排队中的 job 发指令，`agent_kill` 取消 job 的当前 turn。新起的 subagent job 只看到任务（或按 `fork` 看到父对话），只回传一份最终报告。它们不在顶层 tools 数组声明，只出现在 system prompt 的 `<codemode>` 段中，并通过脚本 `tools.agent_prompt(input)`（等）调用。`agent_prompt` 的描述（同时渲染为 system prompt types 块里的 JSDoc）会列出全部可用 preset——内置 `worker` 加 `agents/*.md` 模板——每个一行写清名字 + description，像 opencode 的 Task 工具。

## 调用形态：三个平级工具

`agent_prompt` 字段：`task`（必填）、`job_id`（可选）、`preset`（模板名；不填 = `worker`，填了 = 模板文件名去 `.md`；只在新起 job 时有效，带 `job_id` 时忽略）、`context`（`fresh` / `fork`；只在新起时有效）。`agent_steer` 字段：`task` + `job_id`（均必填）。`agent_kill` 字段：`job_id`（必填）。没有 `background`、`description` 参数：job 始终后台运行。术语统一：**session** 是主 Agent；**job** 是 subagent job（background job / ACP job），其 id 一律叫 `job_id`。没有 `profile` 字段；旧输入里的 `type` 会被忽略，`preset` 按模板名精确匹配。旧的单个 `agent` 工具名只保留为解析别名（由其 `action` 字段决定动词），不出现在任何 schema 里。

- **agent_prompt（不带 job_id → 新起）**：起一个新的 subagent job。`fresh` 只拿到任务本身（默认）；`fork` 把主 Agent 会话到派生当前 assistant turn 为止的整段历史作为起点，需要父会话存在 assistant 事件。job 始终后台运行（OIR-94；没有前台模式，也没有 `background` 参数）：job 先入队，调用立即返回带 job_id 的 ack，step 边界由 `drain_background` 按 FIFO 顺序逐个运行（每批至多 `subagent_max_parallel` 个），报告以 `agent_report` 事件在后续父消息中送达。在 codemode 里 `await tools.agent_prompt(input)` 返回 Promise，可用 `Promise.all` 并发；每个调用立即 resolve 为该 job 的 ack。
- **agent_prompt（带 job_id → 续跑）**：job 已结束 → 同一 subagent job session 再跑一轮，context 保留（`preset` / `context` 忽略；若原模板文件已被删除，则回退为空描述/空 prompt、`fresh` 临时模板）；job 还在运行/排队中 → 报错并提示用 `agent_steer`；job 不存在或不是本会话的 job → `unknown job "…"`（codemode 脚本中带 `error: ` 前缀；支持无歧义前缀匹配）。
- **agent_steer（带 job_id）**：job 运行中或排队中 → `task` 作为指令在下一步边界注入（排队中的 job 以 steer 事件记在 job 会话上、启动时可见）；job 已结束（idle）→ 报错并提示用 `agent_prompt` 续跑；缺 `job_id` 或 `task` 也报错。
- **agent_kill（带 job_id）**：终止 job 当前 turn，报告 `status` 为 `cancelled`（排队中的 job 被摘除并同样以 cancelled 报告）；已 idle 的 job 幂等返回 already idle；之后仍可用 `agent_prompt` 续跑。未知 job 同样报 `unknown job "…"`（codemode 内带 `error: ` 前缀）。

ack 文本与 `agent_spawn` / `agent_report` payload 都带 `job_id`，供后续 `agent_prompt` / `agent_steer` / `agent_kill` 调用引用；payload 的 `description` 字段是该 preset 模板的 description（或空串）。job_id 与 root session id 同格式：`s_` + 6 个 base36 随机字符（共 8 字符，生成时查库查重）。

## 模板

subagent job 的类型由 **preset**（模板）决定，是带 frontmatter 的 markdown 文件（opencode 风格）：

- 位置：全局 `<配置目录>/agents/*.md` 与项目 `<cwd>/.oir/agents/*.md`（配置目录位置见 [配置目录与 Schema](/zh/docs/config-location/)；`.md` 扩展名大小写不敏感）；同名时项目模板覆盖全局模板（包括内置 `worker`）。
- preset 名 = 文件名去掉 `.md`；文件体就是该 subagent job 的 system prompt，追加在继承自主 Agent（session）的 base prompt 之后。
- frontmatter 字段（逐行 `key: value` 解析，key 转小写并剥离外层成对引号，非完整 YAML；未知键忽略）：`description`（必填，一行简介，进 preset 列表）、`model`（可选，缺省继承父会话模型）、`effort`（可选，缺省继承当前 turn 的 effort）、`context`（`fresh` / `fork`，默认 `fresh`）。旧 `background` 键会被忽略（job 始终后台运行）；`context` 只在调用时未显式给值时用模板默认。
- 解析失败（缺 description、context 非法等）或读不到的文件被跳过，不影响其他模板与 turn。

示例（`.oir/agents/finder.md`）：

    ---
    description: 只找证据、不改文件的搜索子 agent
    effort: low
    ---
    你只负责搜索并报告证据（路径、行号、命令输出），不要编辑任何文件。

## 内置 worker，不可禁用

- 默认提供内置 preset `worker`（只读研究 worker soul：`Read first:` 第 0 步先读指定 skill、禁止改代码或项目文件、仅写报告文件并返回报告路径与 1–2 句摘要；继承父 base 与工具，不再派生 subagent job）。subagent job 无条件禁用嵌套派生（`TurnSetup::worker` 固定 `can_spawn: false` 与空模板列表）。内置 worker 始终可用，无法通过配置关闭（见[配置指南](/zh/docs/configuration/)）；同名文件模板（如 `agents/worker.md`）可覆盖它。
- 当当前 turn 无权派生新 job（如 `subagent_max_depth: 0`）或无模板时，三个 agent 工具不会出现在 codemode 可达集、声明类型与 `<codemode>` 段中；但在校验层，只有新起 job 需要 `can_spawn`，带 `job_id` 的续跑 / `agent_steer` / `agent_kill` 在直接调用时不受深度限制。

## 报告落盘

- 每次 subagent job 正常结束且报告非空时，都会把最终报告写到系统临时目录下 `oir/agent-<8位hex>-report.md`；空报告、运行出错或写盘失败时 `path` 为空串，不影响 turn。被 kill 的 job：排队中被摘除、父 Turn 先取消、或运行中尚无任何 assistant 文本时，报告正文为取消说明且**不写盘**（`path: ""`）；运行中已输出 assistant 文本时，写盘并返回该已有文本（而非取消说明）。
- 后台 `agent_report` 事件的 payload 带 `path` 字段；父会话渲染的 `[subagent job <preset> · <status> · job_id <job_id>]` 头之后会多一行 `report: <path>`（路径为空则不加）。
- 根会话在任何非 text 输出（`json` / `stream-json`，含错误或取消且累计文本非空时）结束时，都会把最终 assistant 文本写盘并在 result JSON 的 `report_path` 给出该路径；纯文本模式输出不变且不写报告文件。

## 配置与限制

- `subagents`：`on`（默认）/ `explicit`（大小写敏感），也接受布尔值 `true`=`on`；`false` 或 `"off"` 报配置错误（`subagents cannot be disabled: the worker subagent is always available`）；`explicit` 不加硬限制，但会在 `agent_prompt` 描述末尾追加 `" Only use this tool when the user explicitly asks for subagents or delegation."`。
- 内置 `worker` 模板始终存在，不可关闭；同名文件模板可覆盖它。
- `subagent_max_parallel` 默认 20（直接调用内核默认值 `Limits::default()` 为 6），`subagent_max_depth` 默认 1；深度从根 0 起算，因 subagent 固定不可再派生，实际只有 `0`（禁用新起）与 `≥ 1`（允许根派生）两档效果（带 `job_id` 的续跑、`agent_steer` 与 `agent_kill` 不分配新会话，不受深度限制）。
- job 会话以 `parent_session`、`spawn_event` 与 `agent` 列关联父 Turn（`sessions` 表列名与 `SessionInfo` 字段均为 `agent`，事件 payload 中键名为 `preset`，两者值均为模板名）；直接 `agent_prompt` 调用记录 `agent_spawn` / `agent_report` 事件，codemode 脚本内层调用不写外层 `agent_spawn`（仍写 `agent_report`，见 [工作原理](/zh/docs/architecture/)）。
