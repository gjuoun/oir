---

title: 工作原理
description: 三层职责、默认 daemon 模式与 Turn 生命周期；其余主题链接到归属页。
order: 2
section: runtime
---

# 工作原理

oir 用一个 Turn 循环把用户输入、模型回复和工具调用串起来；下面按概念说明各部分如何协作，不涉及内部代码结构。各主题的细节都在归属页，这里只链接不复述。

## 三层职责

| 层     | 职责                                                                                                                                                                                                                  |
| ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | 解析 CLI 参数与配置，把每条 headless 命令发给按配置目录隔离的本地 daemon，并把流式事件与最终结果渲染成 CLI 输出。                                                                                                     |
| kernel | 运行 Turn 循环、事件存储与模型请求，并接入 hooks、MCP、codemode 与子 agent。                                                                                                                                          |
| tools  | 声明全部 10 个内建工具 spec（6 个本地执行工具 read / media_read / write / edit / bash / process，加 3 个 `agent_*` 与 `codemode`），执行 6 个本地工具（`media_read` 的模型请求在 kernel），并负责后台进程与输出截断。 |

三层只通过纯数据（工具调用请求、工具结果、工具描述）交互；kernel 与 tools 不依赖 client。

## 默认 daemon 模式

CLI 进程本身不跑 Turn：每条 prompt / session 命令把参数发给按配置目录隔离的本地 daemon，daemon 运行在单线程 `current_thread` Tokio runtime + `LocalSet` 上，并发推进各会话并共享 `Config`、`Bundle`（预组装系统提示与 hooks）、`mcp::Supervisor`、按 DB 隔离的 `Store`、`Sessions` 控制状态与按线程惰性复用的 QuickJS `AsyncRuntime` 池（上限 2）。daemon 常驻运行直到通过 `oir serve stop` 显式停止（先 flush 所有 store，再退出并删除 socket；Windows 命名管道随进程消失）；`oir serve start|restart|status` 用来开关或查询 daemon。配置目录与 daemon 文件位置见 [配置目录与 Schema](/zh/docs/config-location/)，生命周期与 socket 细节见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式。

## Turn 生命周期

每个 Turn 在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **前置 hooks**：`session_start` 仅在 root Turn（`depth == 0`）首次进入本进程内该会话时触发一次；prompt 非空时触发 `user_prompt`，`block` 会把 head 退回、以 `steps: 0` / `stop_reason: "blocked"` 结束 Turn（并发出 `TurnEnd` 与 `turn_end` notification），`context` 作为上下文事件注入。
3. **步骤循环**（无步数上限）：
   - 回收后台工作：按 `subagent_max_parallel` 顺序执行排队中的后台子 agent（FIFO，每批至多 `max_parallel` 个），并注入已完成的 notify 后台 shell 任务 `<bash-result>`。
   - 压缩与模型流：每轮复用增量 `MessageCache` 重建消息；估算 token，达到由模型 `contextWindow` 与生效输出上限推导的阈值且存在可裁剪边界时先做压缩；模型请求返回 `Err(overflow)` 时用精简式压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage（有文本或思考 delta 时附带 `ttft_ms` / `decode_ms` 计时）。
   - 模型因 `max_tokens` 截断时，未完成的工具调用写成“未执行”错误结果；连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 没有工具调用时依次检查：先应用到达的 `steer`（有则直接进入下一步）；仅在 `stop_reason` 为 `end_turn` 时运行 stop hooks（连续上限 8）；没有 `continue` 则先 `drain_background`（顺序运行排队子 agent 并写入 `agent_report`）、再注入已完成的 notify 后台 shell 任务 `<bash-result job-id="…">`（只含退出码/状态与命令首行，不含输出尾部；有则继续下一步）、再等待运行中的 notify 后台 shell 任务完成（有完成结果则继续下一步）；否则发出 `TurnEnd`、触发 root-only `notify_turn_end` 并结束。
   - 有工具调用时逐个执行并写入工具结果（按名分发：`agent_prompt` / `agent_steer` / `agent_kill` → `codemode` → `mcp__<server>__<tool>` → 内建工具）。直接 `agent_prompt` 与 codemode 内 `await tools.agent_prompt(...)` 都不在工具执行期跑子 agent：两者只把准备好的 `PreparedAgent` 入队并立即返回 ack（codemode 内由 `AgentSlots` 在准备阶段按 `subagent_max_parallel` 排队），真正执行发生在后续步骤边界或 Turn 结束的 `drain_background`（`agent_steer` / `agent_kill` 转发指令或取消）。
   - 工具调用滑动窗口（每个 session 最近 10 次；内层 codemode 调用与外层 `codemode` 调用都计入，非 `process` 记为非 poll，`process` 的 `status` / `list` 记为 poll）中出现连续 3 个 poll 且本会话有 running 的 `notify: true` 后台任务时，在批次末尾触发后台任务轮询上限：等待 notify 任务完成并在下一步注入 `<bash-result>` 继续，若已无 running notify 任务则以 `poll_limit` 结束（同一批内第 4 个 `status`/`list` 直接返回错误）。
     取消信号会传播到所有子任务，并在步骤开始、等待或读取模型流以及工具执行前检查。

## 事件存储

会话的事件树、分支、会话控制（steer/queue/stop）与 blob 去重规则见 [会话与事件存储](/zh/docs/sessions/)。

## 上下文压缩

压缩阈值见 [会话与事件存储](/zh/docs/sessions/) 的「压缩阈值」。token 估算以最近一次模型回复的 usage 为锚点；缓存式压缩复用系统提示、工具定义与历史并追加压缩指令（摘要预算 32,000 tokens），摘要请求溢出时自动回退到精简式压缩（空工具列表、裁剪后的纯文本对话记录，预算按 `request_bytes` 估算折半且封顶 120,000 tokens）；摘要写成 `compaction` 事件，回放时以 `<conversation-summary>` 与可见历史合并（保留预算取 20,000 tokens、阈值/8、估算值/4 中的最小值），并使增量 `MessageCache` 回退到全量回放。

## codemode 沙箱

执行模型与限额见 [codemode 沙箱](/zh/docs/codemode/)。

## 模型调用

四家 wire API、凭据与重试策略见 [模型与 Provider](/zh/docs/models/)。

## 工具执行

工具调用没有权限 gate（OIR-90 删除了 permission 系统）：解析后的调用直接执行；`before_tool` / `after_tool` hook 只环绕经 dispatch 的内建工具（含 codemode 内层调用，外层 `codemode`、`agent_prompt` / `agent_steer` / `agent_kill` 与 MCP 不经过；`media_read` 的 `after_tool` 在图片读取阶段结束后、模型问答之前触发；这两个事件的 hook notice 会被丢弃）。system prompt 组装顺序见 [codemode 沙箱](/zh/docs/codemode/)（子 agent 只拿 `base` + 模板正文 + `<codemode>`）。

## 扩展面

- **hooks** 见 [Hooks](/zh/docs/hooks/)。
- **MCP** 见 [MCP](/zh/docs/mcp/)。
