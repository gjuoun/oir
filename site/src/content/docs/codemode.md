---

title: codemode 沙箱
description: 独立 JavaScript 沙箱、64 MiB 堆、无墙钟上限与 tools 调用。
order: 6
section: capabilities
---

# codemode 沙箱

`codemode` 工具在独立的 JavaScript 沙箱里运行 async JavaScript，把多次工具调用编排在一个 step 内完成。kernel 恒为 codemode-only：模型每次请求的顶层 tools 数组只声明 `codemode`，没有 config 开关，也没有传统顶层工具面。

## codemode-only 与 `<codemode>` 段

- 顶层只声明 `codemode`；其余工具只出现在 system prompt 的 `<codemode>` 段与脚本的 `tools.<name>(args)` 中，不进入顶层 tools 数组。
- `<codemode>` 段由 kernel 在每个 turn 动态注入；root system prompt 顺序是 base → `<rules>`（五条：Promise.all 批处理、先跑定向验证/全量 gate 只在最后跑一次、长命令直接后台且不 sleep/轮询、简洁回答、展示读改路径）→ `<codemode>` 段 → `append_system_prompt`（root 专属，非空时）→ `<project_context>`（root 专属，存在上下文文件时，文件规则见 [配置目录与 Schema](/zh/docs/config-location/)）→ `<cwd>`（工作目录绝对路径，放末尾因为 cwd 可能变动）；`<rules>`、`<project_context>` 与 `<cwd>` 仅 root 有；各段在会话内字节稳定，不扰动 prompt cache。
- 段内不再有每工具 `### name` 分段：prose 头（含 Batching 与 Raw text blocks 两个 `ts` 示例块）之后只有一个末尾 `ts` types 块（共 3 个 `ts` 围栏），集中声明 `declare const blocks: ...`、`declare function log(...values: unknown[]): void;` 与单个 `declare const tools: { ... }`。每个工具成员上方是单行 JSDoc（`/** <description> */`），每个参数字段尾随单行 `// <description>` 并在同一对象内按列对齐；返回类型统一为 `Promise<string>`（不再有 `ToolResult` / `JsonValue` 别名）。取参对象按 schema 递归渲染（深度 3，超出、`$ref`、`allOf` 记为 `any`），required 按数组序在前、可选参数按字母序在后；数组渲染为 `Array<T>`，enum 为字面量并集；非 object schema 记为 `args: object`。工具通常用对象取参：`tools.read({ path })`；当 schema 恰有一个必填字符串字段时，任意非对象入参都会包装成该字段的对象（如 `tools.read("a.txt")`；传非字符串时由工具自身校验拒绝），其他工具传入非对象会返回说明预期形状的错误字符串。
- 段有 16,000 字节预算；累计超预算后，剩余工具压缩成一行 `Signatures omitted for length: <name>, ...`，工具名仍可见，且不进入 types 块。
- 段前言和 `codemode` 工具描述都写明批处理规则：独立调用用 `Promise.all` 并行发起；前言还写明 Waiting / Long commands 规则：后台 job 完成或被杀会以 `<bash-result job-id="…">` 唤醒（没事做就结束 turn，不要用 `sleep` 等），预计超过几秒的命令（build / test / clippy / repo gate / lint / install）直接用 `background: true`。

## 执行模型

- 每次调用都新建一个 JavaScript 上下文（运行时在调用间复用，上下文销毁后不保留 JS 状态）。
- 脚本作为 async IIFE 执行，因此 top-level `await` 与 `return` 可用；微任务会在返回前跑完。
- prelude 提供 `log(...values)`（结构化 XML 输出）、初始 `ALL_TOOLS` 以及 `tools` 代理；每次执行前注入本次可达集的 `ALL_TOOLS`（内建 + MCP 的 `{name, description, input_schema}` 列表）。

## 调用工具

- 脚本里用 `tools.<name>(input)` 调用工具，返回 Promise 并经宿主桥分发；一个脚本装下这一步已知的所有独立调用，不要一个调用写一个脚本：`const [a, b] = await Promise.all([tools.read({ path: "x" }), tools.read({ path: "y" })]); log({ a, b });` 有依赖的调用在脚本内链式等待，不要为了看中间结果就结束回合。
- 每次工具调用都 resolve 成字符串：成功是结果，失败是 `error: …`，脚本不会因此中断（oir 与 pi 不同，pi 仍 throw），因此 `Promise.all([成功, 失败])` 两者都拿到字符串；只有脚本自身的抛错（`throw`）才会让外层结果失败。看到 `error: ` 前缀应换路，不要把失败字符串当成功结果继续使用。
- 可达集是会话全部工具：内建 read/media_read/write/edit/bash/process/agent_prompt/agent_steer/agent_kill 与 MCP wire 名（`mcp__<server>__<tool>`）；当前 turn 无权派生新 job（深度达上限）时三个 agent 工具从段与可达集中剔除。`tools.media_read({path, query?})` 看图回答：图片经一次新的模型请求得到文本回答，专用模型见 config `media_read`（见 [配置指南](/zh/docs/configuration/)）。
- MCP 工具只能在脚本里调用（如 `await tools.mcp__<server>__<tool>({ ... })`），与直接 MCP 调用走同一 supervisor；MCP 不顶层声明，但出现在 `<codemode>` 段与 `ALL_TOOLS` 中。
- 脚本内每次 `tools.<name>` 调用都直接分发执行（无权限 gate）；内建工具的 `before_tool` / `after_tool` hook 仍可介入（MCP、三个 agent 工具与 codemode 外层不经过这两个事件）。
- codemode 不能递归调用自己；`then` 也不是合法工具名：`tools.then` 为 `undefined`（避免被 Promise 当成 thenable），调用它会抛 JS TypeError，而不是返回工具结果。
- 只有外层的工具结果写入事件存储，内层工具结果只回传给脚本。
- `tools.bash` 的 blocking 调用最多等固定 30 s（无 config 覆盖、无 per-call `timeout_ms`；已知长命令 cargo test/build/check/clippy、scripts/check.sh、feature-gate 前台只探 5 s）：到点还在跑就软截断转后台 job（notify=true、owner=当前 session），返回 `[job <id> pid <n>]` 加 `Still running after <timeout_ms> ms — moved to background; its completion arrives as a <bash-result job-id="…"> message; DO NOT POLL.`（通用为 `30000 ms`，5 s 探针为 `5000 ms`），进程继续跑、输出继续捕获，不再杀进程组。长任务也可直接用 `tools.bash({ command, background: true })` 立刻拿到 `[job <id> pid <n>]`；`notify` 默认 true，server/watcher 用 `notify: false` 保持静默（不唤醒、不等待）；完成或被杀以 `<bash-result job-id="…">` 到达——即使模型已结束 turn 也会等它完成再继续，DO NOT POLL；`tools.process({ action: "status" | "kill", job_id })` 只用于一次性 status 或 kill；每个 session 保留最近 10 次工具调用（`status`/`list` 记为 poll，`kill`、其他工具及外层 `codemode` 调用都记为非 poll），当窗口内出现连续 3 个 poll 且该 session 当前有 running 的 `notify: true` 后台 job 时触发 poll limit：第 3 次 `status`/`list` 本身仍成功，随后在批次末尾掐断 turn（等该 notify job 完成、注入 `<bash-result job-id="…">` 后继续 loop，或已无 running notify job 时以 `poll_limit` 结束；同批内第 4 次 `status`/`list` 返回 `error: poll limit reached (3 consecutive process status calls) — end your turn; the completion arrives as a <bash-result job-id="…"> message`；没有 running 的 `notify: true` 后台 job 时永不触发，读已完成 job 的输出合法）；turn 开始时和每次注入 `<bash-result job-id="…">` 后重置窗口；status 查到 job 还在跑时文本末尾带 `[job still running — DO NOT POLL; end your turn and the completion arrives as a <bash-result job-id="…"> message]`（completed/killed 不带）。前台 `sleep` 是纯等待：命令以 `sleep <n>`（n ≥ 2 s 或参数不可解析）开头且未带 `background: true` 时立即返回 `error: foreground sleep is not allowed — end your turn; the harness resumes you when the background job completes …`，不占 30 s blocking 槽（短 `sleep 0.1` 循环与后台 sleep 仍放行）。

## 原始文本块

- 脚本里用独立成行的 `// __block.<name>` 与 `// __end__` 包住原始文本：整块从脚本中抽走（含两行标记），块内原始行写到 `<temp_dir>/jun-blocks-<session>/<name>`，脚本顶部注入 `const blocks = { <name>: { name, text, path } };`。
- 用 `blocks.<name>.path` 拿文件路径（例如交给 `tools.read` / `tools.bash`）；同名块重复声明时后者胜，输出前加一行 `[blocks] block "<name>" declared twice — later wins` 警告。
- 没有 `__end__` 的 `__block` 行原样留在脚本里（不报错）；块名只允许 `[A-Za-z_][A-Za-z0-9_.-]*`；`<session>` 取当前会话 id（无则 `default`），`[A-Za-z0-9_.-]` 之外的字符替换成 `_`。

例：

```ts
// __block.notes
line one
line two
// __end__
await tools.write({ path: "notes.md", content: blocks.notes.text });
```

## 并行调用子 agent

- `tools.agent_prompt(input)` 返回 Promise，可以直接 `await`，也可以用 `await Promise.all(items.map(i => tools.agent_prompt({ task: ... })))` 同时派多个子 agent。
- 普通工具（read/write/edit/bash/process）与 MCP 同样返回 Promise，统一用 `await` 或 `Promise.all` 编排。
- 准备阶段并发槽位受 `subagent_max_parallel` 限制（超出的调用按先进先出排队等待而不是被拒绝），随后在步骤边界 / Turn 结束由 `drain_background` 按 FIFO 顺序执行（每批至多 `subagent_max_parallel` 个）。
- `tools.agent_prompt(...)` 从不等待：job 始终入队后台运行，调用立即 resolve 为 job 的 ack，报告后续作为主 Agent 会话中的一条消息到达；脚本自身的 CPU 死循环仍按脚本预算超时。
- job 与脚本解耦运行：父会话拿到外层 `codemode` 结果加上后续的 `agent_report`；脚本内层 `agent_prompt` 调用不写外层 `agent_spawn` 事件。
- `tools.agent_prompt(...)` 立即返回 ack（job 始终后台运行），报告在 subagent job 完成后作为下一条消息到达；`tools.agent_steer({ job_id, task })` 给运行中/排队中的 job 发指令，`tools.agent_kill({ job_id })` 取消其当前 turn。
- 深度限制与 `fork` 的语义与直接调用 `agent_prompt` 相同；达到深度上限而不能派生时脚本会拿到 `error: …` 字符串（不抛错、脚本继续）。

## 限额与输出

- 默认堆 64 MiB、无墙钟上限（`Limits.timeout_ms` 默认 `None`；设为 `Some(ms)` 时恢复 deadline 与中断逻辑）；解释器在字节码之间响应取消，桥在每次内层调用前后检查 deadline（设置时）与取消信号。
- 输出是 `log(..)` 的 `<log>` XML 块（每个 key 一个标签，嵌套对象嵌套、数组重复 `<item>`、值做 XML 转义）；返回值也会被 `log()`；`console.*` 输出作为普通文本追加在 log 块之后；完全没有输出时返回 `(no output: use log(...) to show results)`。所有工具调用（含 `tools.media_read`）都 resolve 到 string，结果不再携带 image block。
