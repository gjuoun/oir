---

title: 工作原理
description: 三层职责、Turn 生命周期、事件存储、上下文压缩、codemode 沙箱与扩展面。
order: 2
section: runtime
---

# 工作原理

oir 用一个 Turn 循环把用户输入、模型回复和工具调用串起来；下面按概念说明各部分如何协作，不涉及内部代码结构。

## 三层职责

| 层     | 职责                                                                                                              |
| ------ | ----------------------------------------------------------------------------------------------------------------- |
| client | 解析 CLI 参数与配置，把每条 headless 命令发给按配置目录隔离的本地 daemon，并把流式事件与最终结果渲染成 CLI 输出。 |
| kernel | 运行 Turn 循环，处理权限决策、事件存储与模型请求，并接入 hooks、MCP、codemode 与子 agent。                        |
| tools  | 提供四个内建工具 read / write / edit / bash，负责后台进程与输出截断。                                             |

三层只通过纯数据（工具调用请求、工具结果、工具分类）交互；kernel 与 tools 不依赖 client。

## 默认 daemon 模式

CLI 进程本身不跑 Turn：每条 `-p` 命令把参数打包发给按配置目录隔离的本地 daemon（Unix domain socket + JSON-lines），daemon 内每个会话并发运行并共享进程资源（tokio runtime、HTTP client、工具注册表、可执行页）。daemon 只要有 session 在跑就保持活跃；最后一个 session 结束后再保活 1 小时（可用 `OIR_DAEMON_IDLE_MS` 覆盖）才干净退出并删除 socket。首次调用会自动拉起 daemon；daemon 不在或崩溃后下次调用重新拉起。

## Turn 生命周期

每个 Turn 在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **前置 hooks**：首次进入触发 `session_start`；每次带 prompt 触发 `user_prompt`，`block` 会把 head 退回并结束 Turn，`context` 作为上下文事件注入。
3. **步骤循环**（默认上限 `max_steps = 200`）：
   - 回收后台工作：按 `max_parallel` 运行排队中的后台子 agent，回收完成的后台 shell 任务。
   - 压缩与模型流：估算 token，达到由模型 `contextWindow` 与 `maxTokens` 推导的阈值时先做压缩；若请求溢出则用更强的压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage。
   - 模型因 `max_tokens` 截断时，未完成的工具调用写成“未执行”错误结果；连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 没有工具调用时运行 stop hooks（连续上限 8）；没有 `continue` 则回收后台工作、发出 `TurnEnd` 并结束。
   - 有工具调用时逐个执行并写入工具结果：`agent` 递归运行子 agent；`codemode` 外层先过权限决策，脚本内每次调用再单独过权限决策（脚本里的 `await tools.agent(...)` 会异步运行子 agent，并发受 `subagent_max_parallel` 限制，等待时不消耗脚本超时预算）；MCP 工具名为 `mcp__<server>__<tool>`；其余交给内建工具。
4. **步骤上限用尽**：回收后台工作、触发 `turn_end` 通知，并以 `max_steps` 结束。

取消信号会传播到所有子任务，并在步骤开始、等待或读取模型流以及工具执行前检查。

## 事件存储

会话以事件溯源树保存在 SQLite：数据库默认位于 `<配置目录>/oir.db`，`--no-save` 使用 `:memory:`（每个会话各自独立）。多个 session 共享同一个库并通过 `busy_timeout` 串行化写入。追加事件会原子移动 head；切换分支只移动 head，不删除已有事件；内容 blob 按 SHA-256 去重。详见 [会话与事件存储](/zh/docs/sessions/)。

## 上下文压缩

压缩阈值由模型 `contextWindow` 与 `maxTokens` 推导（OIR-79，不再是配置键）：先为输出预留 `maxTokens`，窗口 < 512k 时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口未知 (0) 时不压缩。token 估算以最近一次模型回复的 usage 为锚点。缓存式压缩复用系统提示、工具定义与历史并追加压缩指令（摘要预算 32,000 tokens）；请求溢出时改用精简式压缩，构造裁剪后的纯文本对话记录。摘要写成 `compaction` 事件，回放时以 `<conversation-summary>` 与可见历史合并；保留预算取 20,000 tokens、阈值/8、估算值/4 中的最小值。

## codemode 沙箱

codemode 每次调用都新建独立 JavaScript 运行时，默认堆内存 64 MiB、墙钟超时 60 秒。脚本里可以访问 `console`、`text(v)`、全部工具列表与 `tools` 代理；外层调用先过权限决策，脚本内每次工具调用再单独过权限决策。`tools.agent(input)` 返回 Promise，可以 `await` 或用 `Promise.all` 并发；普通工具仍走同步快路径，并发受 `subagent_max_parallel` 限制（超限 FIFO 排队），等待子 agent 的时间不消耗脚本的 60 秒预算。

## 模型调用

已配置的模型决定使用四家 wire API 之一（anthropic、openai-compatible、responses、gemini）：模型 id 先查 `models` 表，再到对应 provider 取 api、base_url 与凭据，凭据来自该 provider 的 `api_key` 或 `api_key_env`。流式请求最多重试 8 次，且只在尚未产生输出增量前重试。详见 [模型与 Provider](/zh/docs/models/)。

## 权限决策

权限决策只有一处：先应用硬限制（read-only 拒绝写/shell/MCP；受保护的敏感目录拒绝；规范化路径阻止逃逸），再按规则 deny > ask > allow 覆盖权限模式。写操作默认受 `write_roots`（默认当前目录）约束；Ask 模式读自动允许，写/shell/MCP 需要询问；Yolo 全放行，但硬限制与 deny 仍生效。headless 没有交互确认者，Ask 与 Review 会返回错误工具结果。

规则写作 `tool` 或 `tool(spec)`：shell 复合命令逐段检查，命令替换与重定向不会被 allow 放行；路径用 glob 匹配；web_fetch 支持 `domain:host`。

## 扩展面

- **hooks**：六个生命周期事件（`session_start` / `user_prompt` / `before_tool` / `after_tool` / `stop` / `notification`）接收 stdin JSON 与环境变量上下文；exit 0 成功，exit 2 阻断或继续；答案可含 context、block/deny、input、content、append、continue。
- **MCP**：通过 stdio 或 HTTP 连接，启动时抓取工具目录快照，支持 tools、resources、prompts。
- **skills 与 commands**：`SKILL.md` 注册并按 slash 展开；命令与技能按配置目录和项目目录加载。
