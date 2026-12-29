---

title: 子 Agent
description: 后台子 Agent：agent_prompt / agent_steer / agent_kill、preset 模板（仅 agents/*.md，无内置模板）、fresh / fork 与并行上限。
order: 4
section: capabilities
---

# 子 Agent

oir 内置子 Agent：通过 `agent_prompt` / `agent_steer` / `agent_kill` 三个工具把任务并行派给后台子 agent，由主会话统一汇总结果。和本地工具一样，它们在 codemode 脚本里用 `tools.agent_prompt({...})` 调用。

## 三个工具

| 工具           | 字段                                                                                                                                                                                                                                                                      | 作用                                                                                                                         |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `agent_prompt` | `task`（必填）、`job_id`（可选）、`preset`（新建 job 时必填；带 `job_id` 续跑时省略）、`context`（`fresh` / `fork`，默认 `fresh`）、`workdir`（可选，新 job 的工作目录）、`timeout_ms`（可选，新起/续跑都生效，从 submit 计时，到期取消并结算 cancelled/outcome=timeout） | 不带 `job_id` 新起一个 job；带 `job_id` 给已结束的 job 再派一轮（保留上下文）                                                |
| `agent_steer`  | `task`、`job_id`（都必填）                                                                                                                                                                                                                                                | 给运行中或排队中的 job 追加指令                                                                                              |
| `agent_kill`   | `job_id`（必填）                                                                                                                                                                                                                                                          | 取消 job 的当前 turn，连带杀其名下子 job 并丢弃排队 steer/pending；父收到一条 cancelled 报告；之后仍可用 `agent_prompt` 续跑 |

- 新起的 job 始终在后台运行：调用只准备并入队，立即返回带 `job_id` 的 ack。用 `Promise.all` 可以一次派出一批子 agent：

```ts
const acks = await Promise.all([
  tools.agent_prompt({ task: "梳理构建脚本与依赖", preset: "finder" }),
  tools.agent_prompt({ task: "梳理 CLI 参数与退出码", preset: "finder" }),
]);
log({ acks });
```

- job 在独立执行器线程上立即并发运行（全 daemon 一个 FIFO 槽位计数，见下方上限）；父会话在后续步骤边界等待本会话的 notify job 全部结算，再把报告按顺序作为 `<agent-result job-id="…" name="…" outcome="…">` `context` 事件注入（正文即报告本身），Turn 结束时同样等待。
- `context: fresh`（默认）只给子 agent 任务本身；`fork` 把父会话到派生时为止的历史一起带过去。
- `workdir`（可选）：新起 job 的工作目录，即子 session 的 cwd（`read` / `write` / `edit` / `bash` 的相对路径都相对它）；相对路径相对父会话 cwd 解析，目录必须已存在，否则报错；不传（或纯空白）继承父会话 cwd；带 `job_id` 续跑时忽略，沿用原 session 的 cwd。
- 带 `job_id` 续跑正在运行或排队的 job 会报错，改用 `agent_steer`；对空闲 job 调用 `agent_steer` 会报错，改用 `agent_prompt`；对空闲 job 调用 `agent_kill` 是幂等的空操作。`agent_kill` 会连带递归终止该 job 名下的子 job（bash/agent/peer），并丢弃排队的 steer 与 stale pending——排队 steer 之后不会再执行，父会话只收到一条 cancelled 报告。

## preset 模板

每个 job 的角色与约束由 **preset**（模板）决定：一个带 frontmatter 的 markdown 文件，文件名去掉 `.md` 就是 preset 名，正文作为子 agent 的 system prompt。

- 位置：全局 `<配置目录>/agents/*.md` 与项目 `<cwd>/.oir/agents/*.md`（同名时项目覆盖全局）。两个目录都纳入 daemon 的配置缓存指纹，改动模板会自动失效缓存。
- 没有内置模板：preset 全部来自这两个目录的用户文件。新建 job 必须带 `preset`（不带且不带 `job_id` 时报错，错误里会列出可用 preset 名）；带 `job_id` 续跑已结束的 job 时可以省略 `preset`。
- frontmatter：
  - `description`（必填）：一行简介，会列在 `agent_prompt` 的可用 preset 列表里。
  - `model`（可选）：覆盖模型 id，默认继承父会话模型。
  - `effort`（可选）：覆盖推理强度，默认继承父 turn。
  - `context`（可选）：`fresh` 或 `fork`，默认 `fresh`。
  - `tools`（可选）：内层工具白名单（`[read, bash]` 流程列表或逗号分隔的工具名，支持内建工具与 `mcp__*`）；省略时允许全部工具。
  - 未知键会被忽略。

示例（`.oir/agents/finder.md`）：

```text
---
description: 只找证据、不改文件的搜索子 agent
effort: low
tools: [read, bash]
---
你只负责搜索并报告证据（路径、行号、命令输出），不要编辑任何文件。
```

## 没有模板就没有 subagent 工具

没有内置的默认 preset：想用子 Agent，就按上面的格式在 `<配置目录>/agents/*.md` 或 `<cwd>/.oir/agents/*.md` 里自己写模板文件（如上例的 `finder.md`；想要通用 worker，就自己放一个 `worker.md`，并在正文里写清角色）。当前 turn 无权派生（子 session 不可嵌套派生，实际深度上限为 1 层）时，或者压根没有任何模板文件时，`agent_prompt` / `agent_steer` / `agent_kill` 三个工具都不会出现在工具面里。`subagents` 设为 `false` 或 `"off"` 仍是配置错误，`"explicit"` 会在工具描述里提示仅在用户明确要求时使用。

子 agent 的 system prompt 为共享 `base` + `<active_agent name="…"/>` + 模板正文 + `<codemode>` + 继承的 `<project_context>` 与 `<cwd>`；root 专有的 `append_system_prompt*` 不会传给子 agent。

## 并行、深度与报告

- `subagent_max_parallel`：默认 **20**（≥ 1），全 daemon 一个计数：queued+running 的子 agent job 总数按每次调用各自的上限判断能否进入，超限时 FIFO 等槽（等槽可被取消），不是每会话或每批次单独一组槽位（codemode 内准备阶段同样适用）。
- `subagent_max_depth` 配置键已删除（OIR-175）：subagent 不可嵌套，子 session 不声明 `agent_*` / `peer_*` 六个工具（`job_*` / `process` 仍可用；模板 `tools` 含 `process` 时三个 `job_*` 均放行，仅含单个 `job_*` 不放行 `process` alias）；配置里再写该键会报 removed 配置错误。
- 每个 job 正常结束时，最终报告写到系统临时目录的 `oir/agent-<8hex>-report.md`，父会话消息里不再有 `report: <路径>` 行，路径只在结果事件 payload 的 `path` 字段里（指该 job 自己的路径）。结果 JSON 里的 `report_path` 是另一个文件：根会话本轮最终文本的落盘路径（仅 `--output-format json` / `stream-json`），与单个 job 的 report 不是同一个。
- 子 session 终态结算前会回收它名下的活 job（含 `notify=false`）：子 session 退出时这些 job 被杀，所以在子 session 里起的常驻 server 随其退出被杀（root session 的 `notify=false` job 保留到注册表淘汰）。

## 与 Peer 的关系

本页描述的是单运行时内的子 Agent（`agent_*` 工具）。把外部 coding-agent harness（如 ACP peer）当持久同事调用的 **Peer** 是另一条能力线（`peer_*` 工具），见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)。
