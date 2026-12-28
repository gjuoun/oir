---

title: 工作原理
description: 三层职责、默认 daemon 模式、Turn 生命周期、会话事件存储与会话控制，以及上下文压缩。
order: 12
section: internals
---

# 工作原理

oir 用一个 Turn 循环把用户输入、模型回复和工具调用串起来；下面按概念说明各部分如何协作，不涉及内部代码结构。各主题的细节都在归属页，这里只链接不复述。

## 三层职责

| 层     | 职责                                                                                                                                                                                                                                                                                                                                                             |
| ------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | 解析 CLI 参数与配置，把每条 print mode 或交互命令发给按配置目录隔离的本地轻量 daemon，并把流式事件与最终结果渲染成 CLI 输出。                                                                                                                                                                                                                                    |
| kernel | 运行 Turn 循环、事件存储与模型请求，并接入 MCP、codemode、子 agent 与 Peer（ACP / 同 daemon oir peer）。                                                                                                                                                                                                                                                         |
| tools  | 声明 10 个静态内建工具 spec（6 个本地执行工具 read / media_read / write / edit / bash / process，加 3 个 `agent_*` 与 `codemode`；另有 3 个 `peer_*` 工具 `peer_prompt` / `peer_steer` / `peer_kill` 由 kernel 在存在有效 peer 模板且非 `type: oir` peer session 时动态声明），执行 6 个本地工具（`media_read` 的模型请求在 kernel），并负责后台进程与输出截断。 |

三层只通过纯数据（工具调用请求、工具结果、工具描述）交互；kernel 与 tools 不依赖 client。

## 默认 daemon 模式

CLI 进程本身不跑 Turn：每条 prompt / session 命令把参数发给按配置目录隔离的本地轻量 daemon（空闲 RSS 约 2 MB）。daemon 运行在单线程 `current_thread` Tokio runtime + `LocalSet` 上，并发推进各会话并共享 `Config`、`Bundle`（预组装系统提示）、`mcp::Supervisor`、按 DB 隔离的 `Store`、`Sessions` 控制状态与按线程惰性复用的 QuickJS `AsyncRuntime` 池（上限 2）。daemon 常驻运行直到通过 `oir serve stop` 显式停止（先 flush 所有 store，再退出并删除 socket；Windows 命名管道随进程消失）；`oir serve start|restart|status` 用来开关或查询 daemon。配置目录与 daemon 文件位置见 [配置目录与 Schema](/zh/docs/config-location/)，生命周期与 socket 细节见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式。

## Turn 生命周期

每个 Turn 在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **步骤循环**（无步数上限）：
   - 回收后台工作：从队列按 FIFO 取出最多 `subagent_max_parallel` 个排队中的后台子 agent **并发执行**，并通过 `inject_completed_peer` 注入已完成的 `<peer-result>`、再注入已完成的 notify 后台 shell 任务 `<bash-result>`。
   - 压缩与模型流：每轮复用增量 `MessageCache` 重建消息；估算 token，达到由模型 `contextWindow` 与生效输出上限推导的阈值且存在可裁剪边界时先做压缩；模型请求返回 `Err(overflow)` 时用精简式压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage（有文本或思考 delta 时附带 `ttft_ms` / `decode_ms` 计时）。
   - 模型因 `max_tokens` 截断时，未完成的工具调用写成“未执行”错误结果；连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 没有工具调用时依次检查：先应用到达的 `steer`（有则直接进入下一步）；然后 `drain_background`（从队列取出最多 `subagent_max_parallel` 个子 agent 并发执行，按完成顺序写入 `agent_report`）、再注入已完成的 peer 报告（`inject_completed_peer`）与 notify 后台 shell 任务 `<bash-result job-id="…">`（只含退出码/状态与命令首行，不含输出尾部；有则继续下一步）、再等待运行中的 notify 后台 shell 任务完成（有完成结果则继续下一步）、再经 `wait_peer_jobs` 等待运行中的 peer job 完成（有完成报告则继续下一步）；否则发出 `TurnEnd` 并结束。
   - 有工具调用时逐个执行并写入工具结果（按名分发：`agent_prompt` / `agent_steer` / `agent_kill` → `peer_prompt` / `peer_steer` / `peer_kill` → `codemode` → `mcp__<server>__<tool>` → 内建工具）。直接 `agent_prompt` 与 codemode 内 `await tools.agent_prompt(...)` 都不在工具执行期跑子 agent：两者只把准备好的 `PreparedAgent` 入队并立即返回 ack（codemode 内由 `AgentSlots` 在准备阶段按 `subagent_max_parallel` 排队），真正执行发生在后续步骤边界或 Turn 结束的 `drain_background`（每批至多 `subagent_max_parallel` 个并发推进，`agent_steer` / `agent_kill` 转发指令或取消）。`peer_prompt` 同样立即返回 ack、后台执行（独立槽位 `peer_max_parallel`，默认 4），完成后在后续步骤边界注入 `<peer-result>`。
   - 工具调用滑动窗口（每个 session 最近 10 次；内层 codemode 调用与外层 `codemode` 调用都计入，非 `process` 记为非 poll，`process` 的 `status` / `list` 记为 poll）中出现连续 3 个 poll 且本会话有 running 的 `notify: true` 后台任务时，在批次末尾触发后台任务轮询上限：等待 notify 任务完成并在下一步注入 `<bash-result>` 继续，若已无 running notify 任务则以 `poll_limit` 结束（同一批内第 4 个 `status`/`list` 直接返回错误）。
     取消信号会传播到所有子任务，并在步骤开始、等待或读取模型流以及工具执行前检查。

## 会话与事件存储

oir 把每个会话保存为 SQLite 里的一棵不可变事件树：Turn、工具结果与压缩摘要都追加为事件，分支只移动 head，从不删除事件。

### 数据库与表

- 数据库文件是配置目录下的 `oir.db`（位置与回退见 [配置目录与 Schema](/zh/docs/config-location/)）。
- 数据库包含 `sessions`、`events`、`mcp_catalog`、`blobs` 与 `projects` 等表。
- 数据库按 `PRAGMA user_version` 执行 v1–v5 迁移：v1 给 sessions 增加 parent_session / spawn_event / agent 与索引，v2 建 `blobs`，v3 建 `projects`，v4 给 mcp_catalog 增加 expires_ns / cache_scope / auth_hash，v5 建 `idx_sessions_cwd_created` 索引供按 cwd 查最新会话。

### 追加、head 与路径

- 追加事件先在内存排队并立即推进内存 head（`parent_id` 指向当前 head）；后台 flusher 在一个 `IMMEDIATE` 事务里批量插入事件并更新 `sessions.head`，读合并未刷盘事件（read-your-writes），Turn 结束时强制 flush。
- 事件路径用递归 CTE 从叶到根取得；当前 head 的路径也按同样方式读取。
- `assistant` 事件 payload 含内容块、`stop_reason` 与 usage（仅写 `input_tokens` / `output_tokens`，不含 `cache_read_tokens` / `cache_write_tokens`）；只有产生文本或思考 delta 的步骤才会记录自埋点的 `ttft_ms`（请求发出→首个 content/thinking delta）与 `decode_ms`（首个 delta→流结束，毫秒），纯工具调用步骤与旧数据不含这两个字段。
- 移动 head 接受完整 id、前缀或后缀（真实事件 id 为 `e_` + 24 位十六进制共 26 字符），非空参数均要求 ≥4 字符（先判长度再查库），传空串 `""` 会把 `sessions.head` 清为 `NULL`；只移动 head，从不删除事件，因此支持 rewind 与分支。

### 会话与 Blob

- 会话记录支持创建、读取、列出根会话（只列根会话，按 `created_ns` 新到旧）与设置标题。新会话（root 与子 agent 共用同一生成器）id 为 `s_` + 6 个 base36 随机字符（共 8 字符），生成时查库查重、冲突重摇；id 不再时间有序，排序看 `created_ns`。导入会话可保留指定的 `opts.id`。子 agent 会话通过父会话、spawn 事件与 agent 字段关联父 Turn；fork 子会话可以把初始 head 指向父事件。`type: oir` peer 会话是普通 root session（`id = job_id`，数据库 `sessions.agent` 列记为 `peer:<模板名>`，`oir session list` 可见、标题 `peer <模板名>`），但不会被 `oir -c` 当作该目录最近会话。
- 内容 blob 以 SHA-256（小写十六进制）为 key 去重，并可按 hash 取回。

### 会话选择与控制

| 命令                               | 行为                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir -p "message"`                 | 一次性（print mode，核心用法）：跑一个 turn、按 `--output-format` 打印后退出，不进入交互循环；非 text 输出格式只在此模式可用。                                                                                                                                                                                                                                                                                            |
| 默认（`oir "message"`）            | 交互模式：先跑 prompt（若有）再进循环；每次运行新建 session，除非 `-c` 继续当前目录最近会话或 `--session <id>` 指定会话。                                                                                                                                                                                                                                                                                                 |
| `--session <id>`                   | 指定会话：存在就续用，不存在就用该 id 新建；`--work-dir <path>` 为本轮指定 cwd（session cwd 与 prompt/tool cwd）。                                                                                                                                                                                                                                                                                                        |
| `oir session list`                 | 每行一个会话（最多返回 1,000 条）：id、`running` / `idle`、created/updated、标题（或 cwd）。                                                                                                                                                                                                                                                                                                                              |
| `oir session show <id>`            | key: value 块：id、title、cwd、created/updated、events、状态、最后 stop_reason、model、usage 汇总、cost、stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。注：因落库只存 `input_tokens`/`output_tokens`（且跳过 `compaction` 事件），`cache_read` 与 `cache_write` 恒为 `0`，cost 也不含缓存 token；完整缓存 usage 与 cost 见 `json`/`stream-json` result。 |
| `oir session steer <id> <text...>` | 在运行中 turn 的下一个 step 边界注入 user 消息；会话空闲时行为同 `queue`。                                                                                                                                                                                                                                                                                                                                                |
| `oir session queue <id> <text...>` | 当前 turn 结束后投递并开始新一轮 turn。                                                                                                                                                                                                                                                                                                                                                                                   |
| `oir session stop <id>`            | 取消运行中的 turn 并清空待投递的 `steer` / `queue`（`stop` 命令本身打印 `stopped <id>` 并退出 0，空闲则退出 1）；被取消的运行进程以 `stop_reason: cancelled` 与退出码 130 结束，会话仍可继续。                                                                                                                                                                                                                            |

对已有运行中 turn 的会话再发 Run 会返回错误。turn 结束后若队列非空，daemon 在同一连接上继续下一轮 turn；steer 以 `steer` 事件落库，并在重建消息时作为 user 消息。

## 上下文压缩

- 压缩阈值由模型的 `contextWindow` 与生效输出上限（`max_tokens` 非 0 时取它，否则取模型 `maxTokens`）推导（不再是配置键，已删键见 [配置指南](/zh/docs/configuration/)）：先为输出预留该上限（若上限 ≥ 窗口则退回整个窗口作为预算），窗口 < 512k（十进制 `512_000`）时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口为 0 时不压缩（配置里的 `contextWindow` 必须为正整数）。
- 样例：128,000 窗口 / 16,384 输出 → 83,712；200,000 / 16,384 → 137,712；1,048,576（1 MiB）/ 384,000 → 332,288（十进制 1,000,000 / 384,000 → 308,000）。
- 压缩结果写成 `compaction` 事件（含摘要、保留起点与模式等）；后续重建消息时，把摘要与保留起点之后的可见历史合并。

阈值见上。token 估算以最近一次模型回复的 usage 为锚点；缓存式压缩复用系统提示、工具定义与历史并追加压缩指令（摘要预算 32,000 tokens），摘要请求溢出时自动回退到精简式压缩（空工具列表、裁剪后的纯文本对话记录，预算按 `request_bytes` 估算折半且封顶 120,000 tokens）；摘要写成 `compaction` 事件，回放时以 `<conversation-summary>` 与可见历史合并（保留预算取 20,000 tokens、阈值/8、估算值/4 中的最小值），并使增量 `MessageCache` 回退到全量回放。

## Host 模式

传入 `--host <TEMPLATE>`（需同时带 `-p`）时，`session_run` 改走 Host 循环（`host_run` / `host_round` / `host_report` / `host_update` / `host_tool` / `host_agent` / `host_tokens` / `host_http` / `host_http_rpc` / `host_session`），不再驱动本地 LLM Turn 循环：

- **启动与续跑**：新建会话记为 `sessions.agent = "host:<TEMPLATE>"` 并在 store 写入 `host_session` 元数据事件（记录 `harness_session_id`）；首次拉起 ACP harness 时在 `session/new` 的 `mcpServers` 里传 http 条目 `{type: "http", name: "oir", url: "http://127.0.0.1:<port>/mcp", headers: [Authorization: Bearer <token>]}`，指向 daemon 启动时绑定的 loopback HTTP MCP 端点（`host_http` / `host_http_rpc`，token 绑定 `(session_id, cwd)`，`POST /mcp` 处理 `initialize` / `tools/list` / `tools/call`，`GET /mcp` 回 405，`DELETE /mcp` 回 200）；`-c` / `-s` 续跑走 ACP `session/load`（同样带上该 http `mcpServers` 条目）；所有 harness 使用同一形态（见 [Host 模式](/zh/docs/host/)）。
- **提示与工具面**：新会话首轮注入 `host_system_prompt`（含 `<oir-mcp>` 段，**不渲染 `<codemode>`**）；六个委派工具的 `peer_*` 复用既有 peer job 注册表，`agent_*` 走独立于 Turn 的 `HostAgentService`（每 job 一个工作线程）。
- **回注、流式与记录**：`host_update` 把 ACP `session/update` 翻译为既有协议 `Line`（单飞排队）；每轮结算向 store 追加 `user`、`assistant` 与 `tool_result` 事件，并由 `host_report` 把新的 `peer_report` / `agent_report` 合并成下一轮 prompt（有 running job 时最多等待 30 分钟）。空闲 Host 会话经 `oir session queue` / `steer` 唤醒时也按 `sessions.agent` 的 `host:<TEMPLATE>` 标签回到 Host 循环（模板缺失或非 `acp` 时报错，不启动普通 turn）。

详细用法与限制见 [Host 模式](/zh/docs/host/)。

## codemode 沙箱

执行模型与限额见 [codemode 沙箱](/zh/docs/codemode/)。

## 模型调用

四家 wire API、凭据与重试策略见 [模型与 Provider](/zh/docs/models/)。

## 工具执行

工具调用没有权限 gate：解析后的调用直接执行。子 Agent 没有内置模板：preset 全部来自全局与项目 `agents/*.md`，新起 job 的 `agent_prompt` 必须带 `preset`；没有任何模板（或当前 turn 无权派生）时三个 `agent_*` 工具不声明。system prompt 组装顺序见 [codemode 沙箱](/zh/docs/codemode/)（子 agent 拿到 `base` + `<active_agent name="…"/>` + 模板正文 + `<codemode>` + 继承的 `<project_context>` 与 `<cwd>`，不含 root 专有的 `append_system_prompt*`）。

## 扩展面与路线图

- **Host 模式** 见 [Host 模式](/zh/docs/host/)。
- **子 Agent** 见 [子 Agent](/zh/docs/subagents/)。
- **Peer 同事** 见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)。
- **MCP** 见 [MCP](/zh/docs/mcp/)。
- **计划中方向** 见 [路线图](/zh/docs/roadmap/)。

**skills** 与 **commands**（自定义 slash commands）故意不做，因为 oir 围绕轻量与 print mode 设计，不需要它们；不是待办（见 [快速开始](/zh/docs/getting-started/)）。
