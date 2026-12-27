---

title: 工作原理
description: 三层职责、默认 daemon 模式与 Turn 生命周期；其余主题链接到归属页。
order: 2
section: runtime
---

# 工作原理

oir 用一个 Turn 循环把用户输入、模型回复和工具调用串起来；下面按概念说明各部分如何协作，不涉及内部代码结构。各主题的细节都在归属页，这里只链接不复述。

## 三层职责

| 层     | 职责                                                                                                              |
| ------ | ----------------------------------------------------------------------------------------------------------------- |
| client | 解析 CLI 参数与配置，把每条 headless 命令发给按配置目录隔离的本地 daemon，并把流式事件与最终结果渲染成 CLI 输出。 |
| kernel | 运行 Turn 循环、事件存储与模型请求，并接入 hooks、MCP、codemode 与子 agent。                                      |
| tools  | 提供六个本地内建工具 read / media_read / write / edit / bash / process，负责后台进程与输出截断。                  |

三层只通过纯数据（工具调用请求、工具结果、工具描述）交互；kernel 与 tools 不依赖 client。

## 默认 daemon 模式

CLI 进程本身不跑 Turn：每条 prompt / session 命令把参数发给按配置目录隔离的本地 daemon，daemon 内每个会话并发运行并共享进程资源（tokio runtime、HTTP client、工具注册表、可执行页）。daemon 常驻运行直到通过 `oir serve stop` 显式停止（先 flush 所有 store，再退出并删除 socket；Windows 命名管道随进程消失）；`oir serve start|restart|status` 用来开关或查询 daemon。配置目录与 daemon 文件位置见 [配置目录与 Schema](/zh/docs/config-location/)，生命周期与 socket 细节见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式。

## Turn 生命周期

每个 Turn 在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **前置 hooks**：首次进入触发 `session_start`；每次带 prompt 触发 `user_prompt`，`block` 会把 head 退回并结束 Turn，`context` 作为上下文事件注入。
3. **步骤循环**（无步数上限）：
   - 回收后台工作：按 `max_parallel` 运行排队中的后台子 agent，回收完成的后台 shell 任务。
   - 压缩与模型流：估算 token，达到由模型 `contextWindow` 与 `maxTokens` 推导的阈值时先做压缩；若请求溢出则用更强的压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage，附带 `ttft_ms` / `decode_ms` 计时。
   - 模型因 `max_tokens` 截断时，未完成的工具调用写成“未执行”错误结果；连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 没有工具调用时运行 stop hooks（连续上限 8）；没有 `continue` 则先等运行中的 notify 后台 shell 任务（有完成结果就注入 `<bash-result>`——自带退出码与输出末尾——并继续下一步），再回收后台工作、发出 `TurnEnd` 并结束。
   - 有工具调用时逐个执行并写入工具结果：`agent_prompt` 递归运行子 agent（`agent_steer`/`agent_kill` 转发指令/取消）；`codemode` 脚本内每次调用直接分发（脚本里的 `await tools.agent_prompt(...)` 会异步运行子 agent，并发受 `subagent_max_parallel` 限制，调用立即返回 ack、报告后续到达）；MCP 工具名为 `mcp__<server>__<tool>`；其余交给内建工具。
   - 工具调用滑动窗口（每个 session 最近 10 次；codemode 内层调用各自计入，外层 codemode 不计）中出现连续 3 个 `process` 的 `status`/`list` 且本会话有 running notify 后台任务时，触发后台任务轮询上限：等待 notify 任务完成、注入 `<bash-result>` 后继续下一步，或按 `poll_limit` 结束。
取消信号会传播到所有子任务，并在步骤开始、等待或读取模型流以及工具执行前检查。

## 事件存储

会话的事件树、分支、会话控制（steer/queue/stop）与 blob 去重规则见 [会话与事件存储](/zh/docs/sessions/)。

## 上下文压缩

压缩阈值见 [会话与事件存储](/zh/docs/sessions/) 的「压缩阈值」。token 估算以最近一次模型回复的 usage 为锚点；缓存式压缩复用系统提示、工具定义与历史并追加压缩指令（摘要预算 32,000 tokens），请求溢出时改用精简式压缩、构造裁剪后的纯文本对话记录；摘要写成 `compaction` 事件，回放时以 `<conversation-summary>` 与可见历史合并，保留预算取 20,000 tokens、阈值/8、估算值/4 中的最小值。

## codemode 沙箱

执行模型与限额见 [codemode 沙箱](/zh/docs/codemode/)。

## 模型调用

四家 wire API、凭据与重试策略见 [模型与 Provider](/zh/docs/models/)。

## 工具执行

工具调用没有权限 gate（OIR-90 删除了 permission 系统）：解析后的调用直接执行；`before_tool` / `after_tool` hook 只环绕内建工具的 dispatch（codemode 外层、`agent_prompt` / `agent_steer` / `agent_kill` 与 MCP 不经过）。

## 扩展面

- **hooks** 见 [Hooks](/zh/docs/hooks/)。
- **MCP** 见 [MCP](/zh/docs/mcp/)。
