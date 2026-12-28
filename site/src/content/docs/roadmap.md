---

title: 路线图
description: 计划中的能力方向：Peer 的下一步与 Swarm 蜂群演进（尚未实现）。
order: 13
section: internals
---

# 路线图

> **状态说明**：本页列出的条目均为 **计划中（Planned）**，**尚未实现**，目前没有对应的 CLI flag、配置键或工具接口。当前版本已可用的能力见 [快速开始](/zh/docs/getting-started/)、[CLI 参考](/zh/docs/cli/)、[Swarm 蜂群](/zh/docs/subagents/) 与 [Peer 同事](/zh/docs/peers/)。

## Peer 下一步

`type: acp` 与 `type: oir`（第一版）已经上线：把外部 coding-agent harness 经 ACP 当同事调用，或在同一个 daemon 里用另一个模型新开 oir session 当同事（`peer_prompt` / `peer_steer` / `peer_kill`，见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)）。计划中的方向：

- **`type: shadow`**：经 shadow-agent 的 HTTP+SSE API 接入。
- **远程与复用**：远程主机上的 oir（`host:`）、挂已有 session（`session:`）、另一个 daemon（`config_dir:`）。
- **Swarm 调度**：更高层的多 peer 任务分发与汇总（目前已经支持按 `peer_max_parallel` 并发跑多个 peer job）。
- **`oir acp` server**：让 oir 自己也是一个 ACP agent，外部 client 可以直接接入（与已上线的 [Host 模式](/zh/docs/host/) 方向相反：Host 模式是 oir 作为 ACP client 拉起外部 harness）。
- **权限与进度**：权限审批 UI，以及运行中的进度流（目前只有完成后的 report）。
- **steer 原生化**：为 `type: acp`（如 agy 的 native steer hook spool）提供中途注入，替代其当前的排队 fallback（`type: oir` 已支持原生 steer）。

## Swarm 蜂群演进

当前版本已实现单运行时内的 [Swarm 蜂群](/zh/docs/subagents/)（`agent_prompt` / `agent_steer` / `agent_kill`、内置 `worker` 与 `agents/*.md` preset、`fresh` / `fork` 上下文、默认并行上限 `subagent_max_parallel: 20` 以及报告回传父会话）。后续 Swarm 演进会围绕多协作方的编排方向继续推进。
