---

title: 工作原理
description: 三层职责、默认 daemon 模式、Turn 生命周期、会话事件存储与会话控制，以及上下文压缩。
order: 12
section: internals
---

# 工作原理

oir 用一个 Turn 循环把用户输入、模型回复和工具调用串起来；下面按概念说明各部分如何协作，不涉及内部代码结构。各主题的细节都在归属页，这里只链接不复述。

## 三层职责

| 层     | 职责                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| client | 解析 CLI 参数与配置，把每条 print mode 或交互命令发给按配置目录隔离的本地轻量 daemon，并把流式事件与最终结果渲染成 CLI 输出。                                                                                                                                                                                                                                                                                                                               |
| kernel | 运行 Turn 循环、事件存储与模型请求，并接入 MCP、codemode、子 agent 与 Peer（ACP 外部 peer）。                                                                                                                                                                                                                                                                                                                                                               |
| tools  | 静态工具规格表存 12 个内建 spec：5 个本地执行工具 read / media_read / write / edit / bash、3 个 `job_*`、3 个 `agent_*` 与 1 个 `codemode`；模型顶层恒只声明 `codemode`，脚本可达规格由 kernel 按 allowlist、有效 subagent 模板（投影 3 个 `agent_*` 的动态描述与 schema）以及有效 peer 模板（另加 `peer_prompt` / `peer_steer` / `peer_kill` 3 个工具）组装，tools 层直接执行 5 个本地工具（`media_read` 的模型请求在 kernel），并负责后台进程与输出截断。 |

三层只通过纯数据（工具调用请求、工具结果、工具描述）交互；kernel 与 tools 不依赖 client。

## 默认 daemon 模式

CLI 进程本身不跑 Turn：每条 prompt / session 命令把参数发给按配置目录隔离的本地轻量 daemon（空闲 RSS 约 2 MB）。daemon 运行在单线程 `current_thread` Tokio runtime + `LocalSet` 上，并发推进各会话并共享 `Config`、`Bundle`（预组装系统提示）、`mcp::Supervisor`、按 DB 隔离的 `Store`、`Sessions` 控制状态与按线程惰性复用的 QuickJS `AsyncRuntime` 池（上限 2）。daemon 常驻运行直到通过 `oir serve stop` 显式停止（先 flush 所有 store，再退出并删除 socket；Windows 命名管道随进程消失）；`oir serve start|restart|status|list` 用来开关或查询 daemon。各 profile 的 daemon 还在 `127.0.0.1` 上开一个只读 HTTP+SSE 观察 API：端口由系统分配，token 与端口经 `~/.oir/daemon.json` 注册表发现，见 [HTTP 与 SSE 只读 API](/zh/docs/http-api/)。配置目录与 daemon 文件位置见 [配置目录与 Schema](/zh/docs/config-location/)，生命周期与 socket 细节见 [CLI 参考](/zh/docs/cli/) 的 Daemon 模式。

## Turn 生命周期

每个 Turn 在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **步骤循环**（无步数上限）：
   - 回收后台工作：等待本会话 notify 子 agent job 全部结算（job 在独立执行器上并发运行），并通过 `inject_completed_peer` 注入已完成的 `<peer-result>`、再注入已完成的 notify 后台 shell 任务 `<bash-result>`。
   - 压缩与模型流：每轮复用增量 `MessageCache` 重建消息；估算 token，达到由模型 `contextWindow` 与生效输出上限推导的阈值且存在可裁剪边界时先做压缩；模型请求返回 `Err(overflow)` 时用精简式压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage（有文本或思考 delta 时附带 `ttft_ms` / `decode_ms` 计时）。
   - 模型因 `max_tokens` 截断时，未完成的工具调用写成“未执行”错误结果；连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 没有工具调用时依次检查：先应用到达的 `steer`（有则直接进入下一步）；然后等待本会话 notify 子 agent job 全部结算并写入 `<agent-result job-id="…" name="…" outcome="…">` `context` 事件（正文即 report）、再注入已完成的 peer 报告（`inject_completed_peer`，`<peer-result job-id="…" name="…" outcome="…">` `context` 事件）与 notify 后台 shell 任务 `<bash-result job-id="…">`（含退出码/状态、命令首行与末 50 行 / ≤6,000 字符输出 tail；有则继续下一步）、再等待运行中的 notify 后台 shell 任务完成（有完成结果则继续下一步）、再经 `wait_peer_jobs` 等待运行中的 peer job 完成（有完成报告则继续下一步）；否则发出 `TurnEnd` 并结束。
   - 有工具调用时逐个执行并写入工具结果（按名分发：`agent_prompt` / `agent_steer` / `agent_kill` → `peer_prompt` / `peer_steer` / `peer_kill` → `codemode` → `mcp__<server>__<tool>` → 内建工具）。直接 `agent_prompt` 与 codemode 内 `await tools.agent_prompt(...)` 都不在工具执行期跑子 agent：两者只把准备好的 `PreparedAgent` 提交给独立执行器并立即返回 ack（先在全 daemon FIFO 槽位计数中等槽，codemode 内同样适用），执行器线程并发推进（`agent_steer` / `agent_kill` 转发指令或取消），报告在后续步骤边界注入。`peer_prompt` 同样立即返回 ack、后台执行（独立槽位 `peer_max_parallel`，默认 10），完成后在后续步骤边界注入 `<peer-result>`。
   - 工具调用滑动窗口（每个 session 最近 10 次工具调用；内层 codemode 调用计入，外层 `codemode` 不计入；主 poll 工具是 `job_list` / `job_status`，其余工具记为非 poll）中最近 10 次里出现 5 个 poll 且本会话有 running 的 `notify: true` 后台任务时，在批次末尾触发 `poll_limit` 并以 `poll_limit` 结束本轮（不等待 notify 任务，由 runner 在后续轮次注入 `<bash-result>` 唤醒；有 live notify job 时第 5 个查询直接返回错误；没有 live notify job 时永不触发）。
     取消信号会传播到所有子任务，并在步骤开始、等待或读取模型流以及工具执行前检查。

## 会话与事件存储

oir 把每个会话保存为 SQLite 里的一棵不可变事件树：Turn、工具结果与压缩摘要都追加为事件，分支只移动 head，从不删除事件。

### 数据库与表

- 数据库文件是配置目录下的 `oir.db`（位置与回退见 [配置目录与 Schema](/zh/docs/config-location/)）。
- 数据库包含 `sessions`、`events`、`mcp_catalog`、`blobs` 与 `projects` 等表。
- 数据库 schema 为 PRAGMA user_version = 2（16 KiB 页）：sessions、events、blobs、projects、mcp_catalog、counters 与 jobs 表一次建齐；v7 旧库（≤0.0.14）在 open 时自动迁到 v2（一次性原子临时文件替换：整数 id/seq/depth、session 聚合、profile 取打开方配置 profile、jobs 投影从 payload 重建、blobs/projects/mcp_catalog 照搬、v7 payload 原样保留），其它版本仍拒开。事件 id 是租赁整数、seq 是 per-session 租赁序号（崩溃留洞、永不复用）；idx_sessions_cwd_created 供按 cwd 查最新会话，idx_jobs_root 供按根会话读 jobs 投影行（spawn 事件建行、job_ref 事件回放状态、子会话事件累加 n_events）。

### 追加、head 与路径

- 追加事件先在内存排队并立即推进内存 head（`parent_id` 指向当前 head）；后台 flusher 在一个 `IMMEDIATE` 事务里批量插入事件并更新 `sessions.head`，读合并未刷盘事件（read-your-writes），Turn 结束时强制 flush。
- 事件路径用递归 CTE 从叶到根取得；当前 head 的路径也按同样方式读取。
- `assistant` 事件 payload 含内容块、`stop_reason` 与 usage（仅写 `input_tokens` / `output_tokens`，不含 `cache_read_tokens` / `cache_write_tokens`）；只有产生文本或思考 delta 的步骤才会记录自埋点的 `ttft_ms`（请求发出→首个 content/thinking delta）与 `decode_ms`（首个 delta→流结束，毫秒），纯工具调用步骤与旧数据不含这两个字段。
- 移动 head 只接受完整整数事件 id（先 flush 并校验归属本会话），只移动 head、从不删除事件，因此支持 rewind 与分支；游标读用 events_after_seq（per-session seq）与 events_after_id（全局 id）。

### 会话与 Blob

- 会话记录支持创建、读取、列出根会话（只列根会话，按 `created_ns` 新到旧）与设置标题。新会话（root 与子 agent 共用同一生成器）id 为 `s_` + 6 个 base36 随机字符（共 8 字符），生成时查库查重、冲突重摇；id 不再时间有序，排序看 `created_ns`。导入会话可保留指定的 `opts.id`。子 agent 会话通过父会话、spawn 事件与 agent 字段关联父 Turn；fork 子会话可以把初始 head 指向父事件。
- 内容 blob 以 SHA-256（小写十六进制）为 key 去重，并可按 hash 取回。

### 会话选择与控制

| 命令                               | 行为                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir -p "message"`                 | 一次性（print mode，核心用法）：跑一个 turn、按 `--output-format` 打印后退出，不进入交互循环；非 text 输出格式只在此模式可用。                                                                                                                                                                                                                                                                                            |
| 默认（`oir "message"`）            | 交互模式：先跑 prompt（若有）再进循环；每次运行新建 session，除非 `-c` 继续当前目录最近会话或 `--session <id>` 指定会话。                                                                                                                                                                                                                                                                                                 |
| `--session <id>`                   | 指定会话：存在就续用，不存在就用该 id 新建；`--work-dir <path>` 为本轮指定 cwd（session cwd 与 prompt/tool cwd）。                                                                                                                                                                                                                                                                                                        |
| `oir session list`                 | 每行一个会话（最多返回 1,000 条）：id、`running` / `idle`、created/updated、标题（或 cwd）。                                                                                                                                                                                                                                                                                                                              |
| `oir session show <id>`            | key: value 块：id、title、cwd、created/updated、events、状态、最后 stop_reason、model、usage 汇总、cost、stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。注：因落库只存 `input_tokens`/`output_tokens`（且跳过 `compaction` 事件），`cache_read` 与 `cache_write` 恒为 `0`，cost 也不含缓存 token；完整缓存 usage 与 cost 见 `json`/`stream-json` result。 |
| `oir session steer <id> <text...>` | 在运行中 turn 的下一个 step 边界注入 user 消息；会话空闲时报错并提示 `oir -s <id> -p "…"` 续跑。                                                                                                                                                                                                                                                                                                                          |
| `oir session queue <id> <text...>` | 当前 turn 结束后投递；会话空闲时报错并提示 `oir -s <id> -p "…"` 续跑。                                                                                                                                                                                                                                                                                                                                                    |
| `oir session stop <id>`            | 取消运行中的 turn 并清空待投递的 `steer` / `queue`（`stop` 命令本身打印 `stopped <id>` 并退出 0，空闲则退出 1）；被取消的运行进程以 `stop_reason: cancelled` 与退出码 130 结束，会话仍可继续。                                                                                                                                                                                                                            |

对已有运行中 turn 的会话再发 Run 会返回错误。turn 结束后若队列非空，daemon 在同一连接上继续下一轮 turn；steer 以 `steer` 事件落库，并在重建消息时作为 user 消息。

## 上下文压缩

- 压缩阈值由模型的 `contextWindow` 与生效输出上限（`max_tokens` 非 0 时取它，否则取模型 `maxTokens`）推导（不再是配置键，已删键见 [配置指南](/zh/docs/configuration/)）：先为输出预留该上限（若上限 ≥ 窗口则退回整个窗口作为预算），窗口 < 512k（十进制 `512_000`）时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口为 0 时不压缩（配置里的 `contextWindow` 必须为正整数）。
- 样例：128,000 窗口 / 16,384 输出 → 83,712；200,000 / 16,384 → 137,712；1,048,576（1 MiB）/ 384,000 → 332,288（十进制 1,000,000 / 384,000 → 308,000）。
- 压缩结果写成 `compaction` 事件（含摘要、保留起点与模式等）；后续重建消息时，把摘要与保留起点之后的可见历史合并。

阈值见上。token 估算以最近一次模型回复的 usage 为锚点；缓存式压缩复用系统提示、工具定义与历史并追加压缩指令（摘要预算 32,000 tokens），摘要请求溢出时自动回退到精简式压缩（空工具列表、裁剪后的纯文本对话记录，预算按 `request_bytes` 估算折半且封顶 120,000 tokens）；摘要写成 `compaction` 事件，回放时以 `<conversation-summary>` 与可见历史合并（保留预算取 20,000 tokens、阈值/8、估算值/4 中的最小值），并使增量 `MessageCache` 回退到全量回放。

## codemode 沙箱

执行模型见 [codemode 沙箱](/zh/docs/codemode/)；限额见下文「系统提示与 codemode 限额」一节。

## 模型调用

四家 wire API、凭据与重试策略见 [模型与 Provider](/zh/docs/models/)。

## 工具执行

工具调用没有权限 gate：解析后的调用直接执行。子 Agent 没有内置模板：preset 全部来自全局与项目 `agents/*.md`，新起 job 的 `agent_prompt` 必须带 `preset`；没有任何模板（或当前 turn 无权派生）时三个 `agent_*` 工具不声明。system prompt 组装顺序见下文「系统提示与 codemode 限额」。

## 后台任务与轮询限额

- `bash` 默认同步等待最多 30 秒（已知耗时命令如 `cargo test/build/check/clippy`、`scripts/check.sh` 等为 5 秒探针）；到点还在跑会自动转成后台 job 继续运行。`background: true` 立即返回 `[job <id> pid <n>]`。
- `bash` 可选 per-call `timeout_ms`（前后台都收，从启动计时）：到期杀进程组并结算 cancelled / outcome=timeout；前台到期直接返回 timeout 文本结果、不另投 `<bash-result>`（未设 `timeout_ms` 时 30 秒到点仍转后台）。
- 后台 job 完成后，结果在后续步骤以 `<bash-result job-id="…">` 注入。不要轮询，等它回来即可。
- `job_list` 只列本会话的 job；`job_status` 读输出尾部（agent/peer 实时读子会话记录）；`job_kill` 终止 job，连带其名下子 job，丢弃排队 steer 与 stale pending，父会收到一条 cancelled 报告。
- 轮询限额：主 poll 工具是 `job_list` / `job_status`。最近 10 次工具调用里出现 5 次 job 查询，且本会话有运行中的 `notify: true` 后台任务时才触发；没有运行中的 notify job 时永不触发。
- `notify: false` 的后台任务完成时不唤醒会话，适合 server、watcher 这类常驻进程。这类 job 跟着起它的 session 走，子 session 退出时被杀。

源页面：[内建工具](/zh/docs/tools/)。

## 工具输出截断

- `read`、`bash`、`job_status`、`codemode` 与 MCP 结果超过 50,000 字节时，完整内容写到配置目录的 `tool-output/<session>/` 下，工具只返回首尾预览和文件路径。
- shell 类结果（`bash`、`job_*`）保留头 4 KiB / 尾 12 KiB；文件、codemode 与 MCP 类结果保留头 12 KiB / 尾 4 KiB。
- 用 `read` 翻页或用 `bash` 检索，即可继续看完整内容。
- `write` / `edit` 只回执改动，不设上限。

源页面：[内建工具](/zh/docs/tools/)。

## 系统提示与 codemode 限额

- root 会话的 system prompt 按 `base` → `<codemode>` → `append_system_prompt*` → `<project_context>` → `<cwd>` 的顺序组装。`<project_context>` 先加载全局配置目录下的上下文文件，再依次拼接 cwd 及祖先目录的上下文文件；`<cwd>` 放最后。子 agent 拿到 `base` + `<active_agent name="…"/>` + 模板正文 + `<codemode>` + 继承的 `<project_context>` 与 `<cwd>`，不含 root 专有的 `append_system_prompt*`。
- `<codemode>` 段每个可达工具一行 `name — 短描述`；MCP 工具按 `mcp__<server>` 收在 `MCP Servers` 段。
- codemode 沙箱默认堆上限 64 MiB，没有墙钟上限；解释器在字节码之间响应取消。

源页面：[codemode 沙箱](/zh/docs/codemode/)。

## 子 Agent 与 Peer 的并发、报告与限制

- `subagent_max_parallel` 默认 20，是全 daemon 一个计数：queued 与 running 的子 agent job 总数判断能否进入，超限时 FIFO 等槽（等槽可被取消）。codemode 准备阶段同样适用。
- 子 session 不可嵌套，实际深度上限为 1 层。`subagent_max_depth` 已删除（OIR-175）。子 session 不声明 `agent_*` / `peer_*`；模板 `tools` 列表按精确工具名放行（逐项全等匹配，不做别名映射）：列出哪个 `job_*` 名称就只放行哪个，未列出的工具一律不放行。
- 正常结束的 job 最终报告写到系统临时目录的 `oir/agent-<8hex>-report.md`，父会话消息里没有 `report:` 行，路径只在结果事件 payload 的 `path` 字段里。结果 JSON 的 `report_path` 是根会话本轮最终文本的落盘路径，与单个 job 的 report 不是同一个文件。
- 子 session 终态结算前，会回收它名下的活 job（含 `notify=false`）。
- `peer_max_parallel` 默认 10，与子 agent 的上限相互独立；满额时新开或续跑的 `peer_prompt` 立即报错，不排队。
- `peer_steer` 送达运行中的轮次时不带 `fallback`；未在跑时排队并带 `fallback: true`，排队上限 64 条。
- peer 注册表上限 512 条，满时按 LRU 逐出最旧的空闲 job；daemon 退出时终止所有 peer 子进程。
- peer 过程输出保存在 `<config dir>/transcripts/peer-<job_id>-transcript.jsonl`（仅在没有配置目录解析时回退到 `<temp_dir>/oir/`），harness stderr 保存在同目录的 `peer-<job_id>-stderr.log`（私有 `0600`）。peer 的 `usage` 单独记账，不计入父会话合计。
- peer 子进程死亡后会尝试 `session/load` 恢复同一 session；harness 不支持时报错，提示新开 job。
- `agent_prompt` 与 `peer_prompt` 都收可选 `timeout_ms`：从提交或登记时计时，到期取消当前轮并推一条终态 `outcome=timeout` 报告。
- 带 `job_id` 续跑时，正在运行或排队中的 job 会报错，改用 `agent_steer` / `peer_steer`；对空闲 job 调用 steer 会报错，改用 prompt 续跑。
- `agent_kill` 对空闲 job 是幂等的空操作。`peer_kill` 取消当前轮，session 保留，之后仍可用 `peer_prompt` 续跑。两者都会连带终止该 job 名下的子 job（bash / agent / peer），并丢弃排队的 steer 与 stale pending；父会话只收到一条 cancelled 报告。
- `agent_prompt` 的 `workdir` 指定子 session 的 cwd：相对路径相对父会话 cwd 解析，目录必须已存在；不传则继承父 cwd；带 `job_id` 续跑时忽略。`peer_prompt` 的 `workdir` 同理，决定 peer 子进程的 cwd。
- `oir session stop <peer_job_id>` 会报 not running；终止 peer 请用 `peer_kill` / `job_kill`。
- `peer_steer` 以同一 session 的第二条 `session/prompt` 送达运行中的 job（ACP 没有专门的 steer 方法）。harness 交权时前一条 prompt 先以 `end_turn` 结束，本轮等 steer prompt 的响应再结算；harness 忙时拒绝该请求，则在当前 prompt 结束后把指令作为同一轮的下一条 prompt 重发。送达运行中的轮次时 ack 不带 `fallback`；未在跑（启动中、轮间、取消中）时排队并带 `fallback: true`。
- `peer_prompt` 的 ack 是 JSON，带 `job_id`、`peer` 与 `status: "running"`。对空闲 job 调用 `peer_kill` 返回幂等 ack（`status: "idle"`）；缺 `job_id` 或 `job_id` 未知时返回错误。
- 启动阶段被取消的 peer job 例外：其已排队的 steer 以 error 报告呈现，而不是 cancelled 报告。
- `job_status` 默认返回输出的最后 50 行，`tail_lines` 可调（最多 1000 行）。

源页面：[子 Agent](/zh/docs/subagents/)、[Peer 同事](/zh/docs/peers/)。

## MCP 连接与超时

- 握手发送 protocolVersion `2025-11-25`，接受 server 返回 `2025-11-25` / `2025-06-18` / `2025-03-26` 或空/缺省字段，其他值报错。初始化后发 `notifications/initialized`。
- 初始化、列工具与整个连接握手的超时均为 10 秒；工具调用超时 120 秒。三种 transport 一致。
- JSON-RPC 错误以 `JSON-RPC error <code>: <message>` 形式返回；`isError` 映射为工具错误标记。
- http/sse transport 依赖默认开启的 Cargo `tls` feature；stdio 不依赖。
- 多个 server 并行连接，保持配置顺序。daemon 按 `(cwd, mcp_servers)` 缓存 `Supervisor`（上限 64）；缓存驱逐时在途的 stdio 子进程随之被杀。连接失败的 server 在缓存失效前不会重试。
- MCP prompts 目前只有内部查询接口，尚未提供面向模型的工具（partial）。

源页面：[MCP](/zh/docs/mcp/)。

## 扩展面与路线图

- **子 Agent** 见 [子 Agent](/zh/docs/subagents/)。
- **Peer 同事** 见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)。
- **MCP** 见 [MCP](/zh/docs/mcp/)。
- **计划中方向** 见 [路线图](/zh/docs/roadmap/)。

**skills** 与 **commands**（自定义 slash commands）故意不做，因为 oir 围绕轻量与 print mode 设计，不需要它们；不是待办。
