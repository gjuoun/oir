---

title: codemode 沙箱
description: 在 JavaScript 沙箱里用 tools.<name>() 编排工具调用、log() 输出结果与原始文本块。
order: 3
section: capabilities
---

# codemode 沙箱

`codemode` 工具在独立的 JavaScript 沙箱里运行 async JavaScript：一个脚本就能把这一步要做的多次工具调用编排在一起。模型每次请求的顶层 tools 数组只声明 `codemode` 一个工具，其他工具都从脚本里调用。

system prompt 的 `<codemode>` 段每个可达工具一行 `name — 短描述`（内建工具、三个 `agent_*`、有有效 peer 模板时的三个 `peer_*`），不再内联 TS 签名；MCP 工具按 `mcp__<server>` 收在 `- **MCP Servers**` 段里。写脚本前用 `api.get(name)` 拿完整签名，用 `api.search(...)` 列工具。

## 调用工具

- 脚本里用 `tools.<name>(input)` 调工具，返回 Promise：`tools.read({ path: "x" })`、`tools.bash({ command: "ls" })`、`tools.mcp__<server>__<tool>({ ... })`。
- 独立的调用用 `Promise.all` 一起发，有依赖的依次 `await`；一个脚本装下这一步所有已知的调用：

```ts
const [a, b] = await Promise.all([tools.read({ path: "x" }), tools.read({ path: "y" })]);
log({ a, b });
```

- 每次工具调用都 resolve 成字符串：成功是结果，失败是 `error: …`，脚本不会因此中断；只有脚本自己 `throw` 才会让外层结果失败。看到 `error: ` 前缀就换条路。
- 脚本里可以用 top-level `await` 与 `return`；每次调用都是新的 JS 上下文，不保留上次的状态。
- 只有外层 `codemode` 的结果写入会话，内层工具调用的结果只回传给脚本。

## 查工具（api.get / api.search）

- `api.get("read")` 返回该工具的完整声明（jsdoc + 参数签名），可以一次传多个名字：`api.get("read", "bash")`。找不到工具时返回 `unknown tool: <name>` 和最接近的候选名字。
- `api.search("mcp__slim")` 按 `mcp__<server>` 前缀列出该 server 下的工具和短描述；`api.search("web search")` 按关键词搜所有工具的名字与描述（名字命中优先）。
- 两者都返回字符串，脚本里直接 `return api.get("read")` 看结果。`ALL_TOOLS` 每条含 `name` / `description` / `input_schema` / `signature`（`signature` 就是 `api.get` 返回的声明文本），也可以直接遍历。

## 输出

用 `log(...values)` 输出结果：每个 key 一个 XML 标签，嵌套对象嵌套、数组重复 `<item>`。返回值也会被 `log()`；什么都没输出时结果是 `(no output: use log(...) to show results)`。

## 原始文本块

要往脚本里塞大段原文（prompt、markdown 等）时，用独立成行的 `// __block.<name>` 与 `// __end__` 包住：

```ts
// __block.notes
line one
line two
// __end__
await tools.write({ path: "notes.md", content: blocks.notes.text });
```

块内原始行不会进脚本，而是写到临时文件；脚本顶部可以用 `blocks.<name>.text` 拿文本、`blocks.<name>.path` 拿文件路径。

## system prompt 组装顺序

root 会话的 system prompt 按以下顺序组装：`base` → `<codemode>` → `append_system_prompt*` → `<project_context>` → `<cwd>`（`append_system_prompt*` 仅 root 会话拥有；`<project_context>` 先加载全局配置目录下的上下文文件，再依次拼接 cwd 及祖先目录的上下文文件；`<cwd>` 放最后）。子 agent 的组装见 [子 Agent](/zh/docs/subagents/)。

## 子 Agent 与后台任务

- `tools.agent_prompt({ task, preset, workdir?, timeout_ms? })`（新起 job 时 `preset` 必填，续跑带 `job_id` 时省略；可选 `timeout_ms` 到期结算 cancelled/outcome=timeout）立即返回带 `job_id` 的 ack，job 在后台并发执行（受 `subagent_max_parallel` 限流，默认 20），报告稍后作为父会话的新消息到达；用 `Promise.all` 可以一次派出一批。`tools.agent_steer({ job_id, task })` 发指令，`tools.agent_kill({ job_id })` 取消——kill 连带递归终止其名下子 job 并丢弃排队 steer 与 stale pending（排队 steer 之后不会再跑），父收到一条 cancelled 报告，详见 [子 Agent](/zh/docs/subagents/)。
- `tools.peer_prompt({ task, job_id?, peer?, workdir?, timeout_ms? })`（可选 `timeout_ms` 到期取消当前轮并推一条终态 `outcome=timeout` 报告）立即返回带 `job_id` 的 ack，peer job 在后台运行（独立槽位 `peer_max_parallel`，默认 10，满额立即报错不排队），完成后以 `<peer-result job-id="…">` 在后续 step 边界注入父会话（含 `status` / `report` / `transcript_path` / `usage`）。`tools.peer_steer({ task, job_id })` 以同一 session 的第二条 `session/prompt` 送达运行中的 job（送达时无 `fallback`；未在跑的 job 则排队并带 `fallback: true`）；`tools.peer_kill({ job_id })` 取消当前 turn，连带递归终止其名下子 job 并丢弃排队 steer 与 stale pending（排队 steer 之后不会再跑），父收到一条 cancelled 报告，详见 [Peer 同事](/zh/docs/peers/)。
- `tools.bash` 同步等待最多 30 秒，到点还在跑会自动转成后台 job；也可以直接 `background: true`。后台 job 完成后以 `<bash-result job-id="…">` 唤醒会话，不要轮询，详见 [内建工具](/zh/docs/tools/)。

## 限额

沙箱默认堆 64 MiB、没有墙钟上限；解释器在字节码之间响应取消。
