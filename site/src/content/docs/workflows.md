---

title: Swarm 工作流
description: 默认 swarm 编排脚手架：可复制的 workflow 文档与 researcher / builder / reviewer 角色模板，无 workflow 引擎。
order: 5
section: capabilities
---

# Swarm 工作流

oir 不内置 workflow 引擎（也没有 `--workflow` flag）：并行编排靠主会话在 codemode 里用 `agent_prompt` / `agent_steer` / `agent_kill` 派子 agent，报告以消息形式回到主会话。本页提供一份默认的 swarm 脚手架——一份 workflow 文档加三个角色模板，拿来即可用，也可以按你的习惯改。

## 下载

- 工作流文档：[swarm.md](/workflows/swarm.md)
- 角色模板：[researcher.md](/workflows/swarm/researcher.md) · [builder.md](/workflows/swarm/builder.md) · [reviewer.md](/workflows/swarm/reviewer.md)

## 怎么用

1. **（必须）把 workflow 粘进 prompt**：打开 [swarm.md](/workflows/swarm.md)，把全文粘进你的 prompt（或先让主会话读这个文件），再附上这次的任务与验收标准。主会话会按文档里的循环走：侦察 → 拆分 → 一次 codemode 调用里 `Promise.all` 派发 → 结束本轮等报告 → reviewer 的 findings 用 `agent_prompt({ job_id })` 送回同一个 builder → 跑门禁。
2. **（可选）把角色模板装成 preset**：把 `researcher.md`、`builder.md`、`reviewer.md` 拷到全局模板目录 `~/.config/oir/agents/`（即配置目录的 `agents/`；配置目录规则见[配置目录与 Schema](/zh/docs/config-location/)），或项目级的 `<cwd>/.oir/agents/`。装好后派发时加 `preset: "researcher"` 等即可让角色约束（只取证 / 只写本范围 / 只审 diff）自动生效；不装时把角色约束写进每次 `task` 也一样可用。

模板是标准的 subagent preset 文件：frontmatter 只需必填的 `description`，其余 `model` / `effort` / `context` 都可省略（缺省继承主会话）。三个模板都设了 `context: fresh`；researcher / reviewer 还带了内层工具白名单 `[read, bash]`，把「不改文件」落到工具层。

## 角色速览

| 角色             | 职责                                                           |
| ---------------- | -------------------------------------------------------------- |
| 编排者（主会话） | 拆分、派发、汇总、跑门禁                                       |
| researcher       | 只收集证据（路径、行号、命令输出），不改文件                   |
| builder          | 写代码，一人一块互不重叠的文件范围                             |
| reviewer         | 只读 diff 与验收标准，输出 `PASS` 或带 `文件:行号` 的 findings |

## 什么时候不要 swarm

一两个文件的小改动、需要反复试错的探索性调试、范围天然重叠或必须串行的工作——直接在主会话做。验收标准还说不清时，先写清标准（或先派 researcher 调研），再决定是否并行。

## 关于联网搜索

oir 没有内置 web 搜索。需要外部资料时，配一个提供搜索能力的 MCP server，或用一个本身带搜索能力的 peer；没有这两者时，researcher 只基于仓库与本地命令取证，并标注「未联网核实」。原理见 [子 Agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/)。
