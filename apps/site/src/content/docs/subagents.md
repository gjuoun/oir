---

title: 子 Agent
description: 后台子 Agent：agent_prompt / agent_steer / agent_kill、preset 模板（仅 agents/*.md，无内置模板）、fresh / fork 与并行上限。
order: 4
section: capabilities
---

# 子 Agent

oir 内置子 Agent：通过 `agent_prompt` / `agent_steer` / `agent_kill` 三个工具把任务并行派给后台子 agent，由主会话统一汇总结果。它们在 codemode 脚本里用 `tools.agent_prompt({...})` 调用。

## 三个工具

| 工具           | 作用                                                                     |
| -------------- | ------------------------------------------------------------------------ |
| `agent_prompt` | 新起一个 job（必须带 `preset`），或带 `job_id` 给已结束的 job 再派一轮。 |
| `agent_steer`  | 给运行中或排队中的 job 追加指令。                                        |
| `agent_kill`   | 取消 job 的当前轮；之后仍可用 `agent_prompt` 续跑。                      |

参数：`agent_prompt` 收 `task`（必填）、`preset`（新起 job 必填）、`job_id`、`context`（`fresh` / `fork`）、`workdir`、`name`、`timeout_ms`；`agent_steer` 收 `task` 与 `job_id`；`agent_kill` 收 `job_id`。

新起的 job 始终在后台运行，调用会立即返回带 `job_id` 的 ack。用 `Promise.all` 可以一次派出一批：

```ts
const acks = await Promise.all([
  tools.agent_prompt({ task: "梳理构建脚本与依赖", preset: "finder" }),
  tools.agent_prompt({ task: "梳理 CLI 参数与退出码", preset: "finder" }),
]);
log({ acks });
```

报告完成后会以 `<agent-result>` 回到父会话。`context` 默认为 `fresh`（只给任务本身）；`fork` 会带上派生前的父会话历史。并发上限、报告路径与嵌套规则见 [工作原理](/zh/docs/architecture/)。

## preset 模板

每个 job 的角色由 preset 决定。preset 是 `<配置目录>/agents/*.md` 或 `<cwd>/.oir/agents/*.md` 里的一个 markdown 文件，文件名去掉 `.md` 就是 preset 名，正文作为子 agent 的 system prompt。frontmatter 字段见 [配置指南](/zh/docs/configuration/)。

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

oir 没有内置 preset。没有任何模板文件时，`agent_prompt` / `agent_steer` / `agent_kill` 三个工具不会出现在工具面里；当前 turn 无权派生时也是如此。

## 与 Peer 的关系

本页描述的是单运行时内的子 Agent（`agent_*` 工具）。把外部 coding-agent harness 当持久同事调用的 **Peer** 是另一条能力线（`peer_*` 工具），见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)。
