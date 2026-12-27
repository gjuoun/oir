---

title: 路线图
description: 计划中的能力方向：用完即丢、Peer 与 Swarm 蜂群演进（尚未实现）。
order: 12
section: internals
---

# 路线图

> **状态说明**：本页列出的所有条目均为 **计划中（Planned）**，**尚未实现**，目前没有对应的 CLI flag、配置键或工具接口。当前版本已可用能力见 [快速开始](/zh/docs/getting-started/)、[CLI 参考](/zh/docs/cli/) 与 [Swarm 蜂群](/zh/docs/subagents/)。

## 状态总览

| 方向       | 状态   | 说明                                              |
| ---------- | ------ | ------------------------------------------------- |
| 用完即丢   | 计划中 | 一次性、无残留的任务运行方向（尚未实现）          |
| Peer       | 计划中 | 把外部 coding-agent harness 当持久协作者调用      |
| Swarm 蜂群 | 已实现 | 单运行时后台子 agent 蜂群（持续演进方向另行规划） |

## 用完即丢（计划中）

**计划中，尚未实现。** 面向不留持久会话状态的一次性任务执行方向；具体命令行参数、存储策略与行为细节尚未确定，这里不做展开。

## Peer（计划中）

**计划中，尚未实现。** 把外部 coding-agent harness 当作持久协作者来调用：让 oir 不仅能在自身运行时里调度子 agent，也能跨 harness 协作。具体协议、接口与配置尚未定稿。

## Swarm 蜂群演进

当前版本已实现单运行时内的 [Swarm 蜂群](/zh/docs/subagents/)（`agent_prompt` / `agent_steer` / `agent_kill`、内置 `worker` 与 `agents/*.md` preset、`fresh` / `fork` 上下文、默认并行上限 `subagent_max_parallel: 20` 以及报告回传父会话）。后续 Swarm 演进会围绕多协作方的编排方向继续推进，但跨 harness 的 **Peer** 与**用完即丢**在落地前都属于计划中范围。
