# Swarm 工作流（默认脚手架）

把这份文档粘进你的 prompt（或让主会话先读它），再附上你这次的任务与验收标准，即可按下面的编排并行推进。没有 workflow 引擎、没有 `--workflow` flag：编排全靠主会话用 `agent_prompt` / `agent_steer` / `agent_kill`（在 codemode 里调用）完成。

## 角色

- **编排者 = 主会话（你）**：拆任务、派发、汇总、把关；不在子 agent 之间来回转手自己的判断。
- **researcher（调研）**：只收集证据，不改任何文件。报告必须带路径、行号、命令输出或引用原文；找不到证据就明说，没搜到不等于不存在。
- **builder（实现）**：写代码。每个 builder 只负责一块互不重叠的文件范围（one owner per file scope），不碰范围外的文件；改完跑该范围的格式化/测试并在报告里写清结果。
- **reviewer（审查）**：只读本次 diff 与验收标准，不重做实现、不替 builder 改代码。结论只能是：`PASS`，或带 `文件:行号` 的 findings（每条写清问题、影响、建议改法）。

可选：把配套模板装成 preset，派发时用 `preset: "researcher"` 等指定角色（见下载页说明）。不装模板时，把对应角色的一句话约束写进每次 `task` 即可。

## 流程

1. **侦察（recon）**：先派 1–2 个 researcher 并行摸清相关代码、配置与现有测试；信息不足时不要急于拆分。
2. **拆分（split）**：按文件范围把工作切成互不重叠的块；每块写明：目标、负责文件、验收标准、要跑的检查。范围一旦重叠，先重新划分再派发。
3. **派发（dispatch）**：在**一次 codemode 调用**里用 `Promise.all` 把同一批 builder 一起派出去（`preset` 用 `builder`，若你装了模板），拿到 `job_id` 后**结束本轮**，等报告以消息形式回来，不要在同一轮里轮询等待：

```ts
const acks = await Promise.all([
  tools.agent_prompt({ task: "<任务 A：目标、文件范围、验收标准、检查命令>", preset: "builder" }),
  tools.agent_prompt({
    task: "<任务 B：目标、文件范围（与 A 不重叠）、验收标准、检查命令>",
    preset: "builder",
  }),
]);
log({ acks });
```

4. **收报告**：报告回来后逐个核对范围与验收项；缺信息就用 `agent_steer` 追问运行中的 job，用 `agent_prompt({ job_id })` 给已结束的同一 builder 续派纠正（保留它的上下文），不要为同一范围另起一个新 builder。
5. **审查（review）**：builder 全部完成后派 reviewer（`preset: "reviewer"`）：只给它 diff 范围与验收标准，要求输出 `PASS` 或带 `文件:行号` 的 findings。
6. **返工与门禁（gate）**：findings 原样送回对应 builder（同一 `job_id`），改完重审；最后在主会话跑仓库门禁（如 `bash scripts/check.sh` 或项目自己的检查命令），全绿才收尾。

## 什么时候不要 swarm

- 一两个文件的小改动、需要来回试错的探索性调试：直接在主会话做，派发的开销大于收益。
- 范围天然重叠、或必须严格按顺序串行完成的工作：拆不开就不要硬拆。
- 验收标准还说不清时：先把标准写清（或先派 researcher 调研），再决定是否并行。

## 关于联网搜索

oir 没有内置 web 搜索。需要查外部资料时，先给 oir 配一个提供搜索能力的 MCP server，或使用一个本身带搜索能力的 peer；没有这两者时，让 researcher 只基于仓库与本地命令取证，并明确标注「未联网核实」。
