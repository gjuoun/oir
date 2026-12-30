---

title: codemode 沙箱
description: 在 JavaScript 沙箱里用 tools.<name>() 编排工具调用、log() 输出结果与原始文本块。
order: 3
section: capabilities
---

# codemode 沙箱

`codemode` 工具在独立的 JavaScript 沙箱里运行 async JavaScript：一个脚本就能把这一步要做的多次工具调用编排在一起。模型每次请求的顶层 tools 数组只声明 `codemode` 一个工具，其他工具都从脚本里调用。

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

## 子 Agent 与后台任务

- `tools.agent_prompt({...})` 立即返回带 `job_id` 的 ack，报告稍后作为新消息到达；用 `Promise.all` 可以一次派出一批。详见 [子 Agent](/zh/docs/subagents/)。
- `tools.peer_prompt({...})` 同理，详见 [Peer 同事](/zh/docs/peers/)。
- `tools.bash` 后台 job 完成后以 `<bash-result>` 唤醒会话，不要轮询，详见 [内建工具](/zh/docs/tools/)。
