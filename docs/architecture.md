# oir 架构（当前实现）

本文描述 `crates/oir/src` 的当前代码结构，对应 split 后的真实模块图。入口在 `crates/oir/src/main.rs`（调用 `client::cli::run`），库根 `crates/oir/src/lib.rs` 只导出 `client`、`kernel`、`tools` 三层；特性地图见 `docs/features/map.ts`。

## 1. 三层与依赖方向

| 层 | 路径 | 职责 |
|---|---|---|
| client | `crates/oir/src/client/cli` | 解析 CLI 参数、加载配置、驱动一次性的 headless Turn，并渲染输出格式。 |
| kernel | `crates/oir/src/kernel` | Turn 状态机、配置、事件存储、模型调用、工具分发、hooks、MCP、codemode、子 agent 等核心能力。 |
| tools | `crates/oir/src/tools` | 内建工具实现与工具注册表：文件读写/编辑、bash、后台进程、输出截断。 |

依赖方向为 `crates/oir/src/client/cli` → `crates/oir/src/kernel` → `crates/oir/src/tools`。`crates/oir/src/kernel` 与 `crates/oir/src/tools` 不得引用 `crate::client`，由 `scripts/check.sh` 的 boundary stage 强制检查。三层之间通过 `ToolCtx`、`ToolOutput` 等纯数据类型交互。

**Cargo features（lite 构建）**：`crates/oir/Cargo.toml` 的 `default = ["tls"]`，唯一 feature 是 `tls`（默认行为不变）。关掉 `tls` 时只走自有 `http1` 客户端，https 请求与 MCP HTTP/SSE transport 返回明确错误（不 panic），MCP stdio transport 不受影响。lite 构建用 `cargo build --no-default-features`。`tls` 由自有 HTTP/1.1 客户端 + `rustls`（ring provider，`builder_with_provider` 不装全局默认）+ `tokio-rustls` + `webpki-roots`（内嵌 Mozilla 根证书）构成；不再依赖 reqwest / rustls-platform-verifier，因此 macOS 上不链接 CoreFoundation / Security，也不读系统钥匙串（OIR-130a）。

## 2. 模块表

### 2.1 kernel

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| agent | `crates/oir/src/kernel/agent` | 从 store 的 head path 重建 canonical 消息列表（`build_messages`），定义 user/assistant 事件 payload（`user_payload`、`assistant_payload`；assistant 带 usage 与 `ttft_ms`/`decode_ms` 计时）与 system prompt/tool defs（`system_prompt`、`tool_defs`）。 |
| catalog | `crates/oir/src/kernel/catalog/mod.rs` | 模型类型定义：`WireApi`（四家 wire）、`ModelSpec`（`WireApi`、`base_url`、凭据）、`ModelCaps`（reasoning/efforts/fast/fast_tier）与 `CatalogError`；模型只来自显式配置（`Config::resolve_model`），不按 id 前缀猜。 |
| codemode | `crates/oir/src/kernel/codemode` | rquickjs sandbox；`execute` 每次新建 `AsyncContext`（`AsyncRuntime` 经池复用：`sandbox::take_runtime`/`release_runtime`），`__host_call` 与 `__host_agent` 都走 async 宿主桥（agent_* 与 peer_* 工具经 `__host_agent` 并顺延 deadline）、并发由 `turn/agent_slots.rs` 限流；`Limits` 默认 64 MiB 堆、无默认墙钟上限（`timeout_ms: None`，仅 cancellation 中断）；`support` 提供 JS prelude 与输出格式化；`blocks` 把 `// __block.<name>` … `// __end__` 抽到 `<temp_dir>/oir-blocks-<session>/<name>` 并注入 `blocks` 全局。 |
| config | `crates/oir/src/kernel/config` | 分层配置加载；`load` 按默认→用户 config→项目 config→CLI 合并，`config_dir_from` 解析配置目录；`providers`/`resolve` 解析显式 provider/model 声明，类型与逐键应用在 `types`/`apply`。 |
| context | `crates/oir/src/kernel/context` | token 估算与压缩决策；`visible`/`minimal_cut`/`choose_cut`/`keep_budget` 选择保留切片，`compaction_request`/`replay_messages` 生成与回放摘要。 |
| dispatch | `crates/oir/src/kernel/dispatch` | 工具分发；`execute_tool_use` 依次做工具解析→before_tool hooks→execute→after_tool hooks（无权限 gate，OIR-90），`execute_mcp_tool_use` 走 MCP。 |
| hooks | `crates/oir/src/kernel/hooks` | 六个生命周期事件 session_start / user_prompt / before_tool / after_tool / stop / notification；`run_hooks` 合并 plugin 与 shell hook 答案，`notify` 触发通知事件，`HookSpec`/`HookCtx`/`HookEvent` 定义模型。 |
| jobs | `crates/oir/src/kernel/jobs` | 统一 job 注册表（OIR-176 P1）：bash/agent/peer 三类 job 的生命周期行（queued/running/done/cancelled、elapsed、notify、owner、timeout_ms）与 agent 完成报告队列。进程级内存 registry 不落盘，daemon 重启丢全部活 job，遗留进程组也不由 daemon 代管（正常 shutdown 同步杀全部活 bash 进程组与 peer 子进程）；per-job `timeout_ms` 由 watcher 到点置旗并取消当前 turn/等待，kill/timeout 级联与 stop/断开全杀按 owner 树递归（快照 owner 名下全行并丢弃待注入报告，Phase A 先清 steer+取消活父 token，Phase B 再递归杀子，父恰一条 cancelled 报告），子 session 终态结算前回收其名下活 job；bash/peer 生产者镜像写入既有生命周期节点，agent 完成报告由独立执行器直接入队。 |
| llm | `crates/oir/src/kernel/llm` | LLM supervisor；`stream_with` 解析模型与凭据、按 wire 构请求、驱动 transport/parser、转发 delta 并收尾；`RetryPolicy` 最多 8 次，仅在任何输出 delta 之前重试；`Request`/`StreamResult`/`ToolCallAccum`/`Usage`。 |
| peer | `crates/oir/src/kernel/peer` | Peer 同事：模板（`template`/`template_load`/`template_parse`/`payload`，strict frontmatter，项目层一律拒绝 peer 模板（acp 只在用户层），同名覆盖 fail-closed）、ACP stdio client（`acp`/`acp_prompt`/`acp_reader`/`acp_live`：按 id 路由响应、8 MiB 帧上限、16 MiB 通知字节预算、30 s 请求超时、waitid 探测 + 进程组强杀）、后台 job 注册表与生命周期（`job`/`job_tool`/`job_ops`/`job_run`/`job_start`/`job_report`/`session`（含 `prompt_task_stream` 流式转发）/`session_report`/`transcript`，`peer_max_parallel` 槽位、`<peer-result>` 注入、transcript 私有文件；结果以 `context` 事件 `<peer-result job-id="…" name="…" outcome="…">` 注入（正文即 report，转义 `<`/`>` + tainted，usage 只在 payload；旧 `peer_report` 仅旧会话渲染）；事件 kind `peer_spawn`/`peer_turn`/`peer_message`/`peer_tool` 定义在 kernel `types.rs`（`job.rs` re-export）：一轮的 message/thought 事件分段合并为 `peer_message`、tool 事件按 toolCallId 折叠为 `peer_tool`，在 `peer_turn` 前落 events 表（cancelled 轮同样带出 updates），`oir session show` 对 peer 会话追加 clipped `peer_events` 段；transcript 落配置目录 `transcripts/`，解析失败回退 temp 目录）。 |
| mcp | `crates/oir/src/kernel/mcp` | MCP 客户端；解析 config.json 的 `mcp` 键，支持三种 transport：stdio（`command`/`args`/`env`，newline-delimited JSON-RPC，drop 时杀子进程，不依赖 `tls`）、streamable HTTP 与 legacy HTTP+SSE（`type` 选择，后两者需 `tls` feature）；`Supervisor::connect` 建立启动时的工具 catalog 快照，并提供 tools/prompts 调用与渲染。 |
| scope | `crates/oir/src/kernel/scope.rs` | `Scope` 包装 `CancellationToken`；`root`/`child`/`child_token`，父取消传播到所有子孙，子取消不影响父子或兄弟。 |
| store | `crates/oir/src/kernel/store` | SQLite 事件溯源树；`Store::open` 建表并执行 user_version v1–v5 迁移，`append` 插入事件并原子移动 head，`path`/`head_path`/`set_head` 读取或移动 head，`put_blob`/`get_blob` 按 SHA-256 去重。 |
| subagent | `crates/oir/src/kernel/subagent` | 子 agent profile 与 spawn 准备；模板化类型：无内置模板，preset 全部来自 `<配置目录>/agents/*.md` / `<cwd>/.oir/agents/*.md` 文件模板（frontmatter+body，body 追加到子会话 base prompt 后，项目同名覆盖全局；没有任何模板或当前 turn 无权派生时三个 agent 工具不声明，新起 job 必须带 `preset`）、`Limits`（默认 max_parallel=20；无深度配置键，子 session 不可派生，实际深度上限 1 层；`subagents` 支持 on/explicit（不可 disable）），`prepare_spawn` 建 subagent job 的 session（fresh/fork；job 始终后台运行），`report_payload` 生成报告事件（含报告文件 `path`）；`report_file::write_report` 把非空报告写到 `<temp_dir>/oir/agent-<8hex>-report.md`（空/失败返回 None，OIR-117）；child 使用进程级共享的 worker tool defs。 |
| transport | `crates/oir/src/kernel/transport` | HTTP + SSE；`post_stream` 对 http:// 与 https:// 都走自有 http1 客户端（`tls` feature 下 https 套 rustls + webpki-roots；连接超时 30 s、请求与空闲超时 120 s、可取消），`SseParser` 增量解析 event/data 行并忽略无 data 事件。 |
| turn | `crates/oir/src/kernel/turn` | Turn 状态机；入口 `run_turn`/`run_turn_with_events_mcp`，公开 `TurnParams`/`TurnOutcome`/`TurnEvent`/`TurnError`；子步骤位于 `loop`/`step`/`compact`/`pre_hooks`/`stop_hooks`/`output_cut`/`tool_calls`/`subagent`/`agent_executor`/`setup`/`entry`。 |
| stats | `crates/oir/src/kernel/stats.rs` | 可观测性统计：`SessionStats`/`InnerStats` 由事件路径派生（外层/内层 tool_calls 与错误、poll_calls、retries、steps、stop_reasons），result JSON 与 `session show` 共用；codemode 内层计数写入外层 tool_result 的 `stats`，模型重试写 `retry` 事件。 |
| types | `crates/oir/src/kernel/types.rs` | 共享词表：事件 `kind` 常量（user/assistant/tool_result/compaction/context/steer/title/retry，以及 subagent 的 agent_spawn/agent_status、peer 的 peer_spawn/peer_turn/peer_message/peer_tool（agent_report/peer_report 仅旧会话渲染，新 job 结果是 `context` 事件 `<agent-result …>` / `<peer-result …>`））。 |
| cost | `crates/oir/src/kernel/cost.rs` | 费用计算：`compute(usage, cost)` 按每百万 token 单价把 usage 折成 USD 的 `CostBreakdown`（input/output/cache_read/cache_write/total）。 |
| wire | `crates/oir/src/kernel/wire` | 四家 wire adapter 的统一入口；`select` 按 `ModelSpec.wire` 选择，`build` 构造请求；具体实现在 `anthropic`、`completions`、`responses`、`gemini` 子模块。 |

### 2.2 tools

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| mod | `crates/oir/src/tools/mod.rs` | 工具注册表公开 API：`specs` 按稳定顺序返回内建工具描述，`execute` 执行本地工具并按需截断/落盘输出；共享 `ToolSpec`/`ToolOutput`/`ToolCtx`/`FileChange`。 |
| files | `crates/oir/src/tools/files` | read（文本按行、目录列表；图片文件报错并指向 media_read）、media_read（嗅探 magic bytes、走 pi 图片管线得到 image block 数据半；模型请求半在 turn 循环；OIR-130b 起图片 codec 为自研精简 PNG/GIF/BMP/JPEG-baseline + VP8L 无损 WebP + miniz_oxide，渐进/算术 JPEG 与有损 WebP 限内直立原样透传、需解码时报省略，缩放双线性）、write（创建/覆盖并建父目录）、edit（`edits` 数组多块替换：每条 old_string 唯一命中、区间不重叠、空串删除、全有或全无）、bash（cwd 内执行、合并 stdout/stderr、blocking 固定 30 s（已知长命令 cargo test/build/check/clippy、scripts/check.sh、feature-gate 前台只探 5 s）到点仍在跑就软截断转后台 job（notify=true、owner=ctx.session，返回 job 句柄并带 DO NOT POLL），不再杀进程组、输出继续捕获；长任务 background: true 立即返回 job 句柄，notify 默认 true、false 静默；完成/被杀在 turn 末被等待并注入 `<bash-result job-id="…">` 续跑（带末 50 行 / ≤6,000 字符输出 tail，正文转义、tainted）；job_status/job_kill 一次性查/杀（process alias 一轮））；路径解析、输出捕获与大文本快照。 |
| shell | `crates/oir/src/tools/shell` | 后台 shell job 注册表（最多 64 个）与 job_* 工具及 process alias；每个 job 独立进程组、stdout/stderr 合并到有界捕获，waiter 线程回收并记录 running/completed/killed 并唤醒等待者；blocking bash 到点软截断时由 `blocking.rs` 把运行中的 child 连同 reader 与已捕获输出登记为 notify=true job（不杀进程组）；`notify`（默认 true；false 静默）控制完成通知，`has_running_notify`/`wait_completed` 供 turn 末等待；job_list/job_status/job_kill 支持三 kind（process alias 按 action 路由，经 tools::execute 直达仅 bash；64 容量按 delivered/notify:false finished 优先淘汰）；每个 session 保留最近 10 次工具调用的滑动窗口（`status`/`list` 记 poll，`kill` 与其他工具记非 poll），`poll.rs` 的 `record_tool_call`/`reset_poll_count`/`poll_limit_hit` 供 turn loop 调用；窗口内出现 5 个 poll 且本 session 有任一 kind 的 live notify job（`has_live_notify_job`）时限额触发（无 live notify job 时永不触发；拒绝与 turn 末两处同判）。 |

`tools::specs` 广告 13 个静态 spec：read/media_read/write/edit/bash/job_list/job_status/job_kill/process/agent_prompt/agent_steer/agent_kill/codemode；其中 agent_*、job_*、codemode 与 MCP 工具由 Turn 循环（`crates/oir/src/kernel/turn/tool_calls.rs`）分发，直接调用 `tools::execute` 会返回提示错误。Peer 三工具（`peer_prompt`/`peer_steer`/`peer_kill`）不在静态 `specs` 里：仅当当前 turn 有有效 peer 模板时由 Turn 动态声明并分发，`allows_tool` 限制同样生效。工具输出按 per-tool policy（`crates/oir/src/tools/output.rs` 的 `OutputPolicy`：cap + head/tail 预览 + 渐进读取提示）封顶：read/bash/process/codemode/MCP 结果超 50,000 字节时保存完整文件并返回预览，write/edit 不设 cap；MCP 结果（外层与 codemode 内 `tools.mcp__*`）在 `crates/oir/src/kernel/dispatch/mcp.rs` 走同一 `spill_if_needed`。

### 2.3 client

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| cli | `crates/oir/src/client/cli/mod.rs` | CLI 入口，公开 `run` 与参数类型；模块内按 `args`/`prompt`/`render`/`run`/`serve`/`session`/`session_local`/`interactive`/`onboard`/`turn` 以及 `events`/`markdown`/`line_edit`/`tty_read`/`tool_display`/`session_format`/`user_block`/`wrap` 拆分。 |
| args | `crates/oir/src/client/cli/args.rs` | 手写参数解析（无 clap，OIR-90/OIR-125）：位置 PROMPT（`-` 读 stdin）、`--prompt-file`、`-m/--model`、`-p/--print`（一次性）、`-c/--continue`（续该目录最近 session）、`-s/--session [<id>]`（带 id 续用/新建，不带 id 新建）、`--work-dir <path>`、`--output-format`（非 text 仅 `-p`）、`--effort`、`--fast`；默认（无 `-p`）即交互模式，子命令 `session list/show/steer/queue/stop`、`peers`（列出 peer 模板与解析错误行）、`serve` 与 `init`。 |
| prompt | `crates/oir/src/client/cli/prompt.rs` | prompt 文件/stdin（16 MiB 上限）与位置 `-` stdin；`--file` 附件已移除，`PromptParts` 保留空前缀以兼容协议。 |
| run | `crates/oir/src/client/cli/run.rs` | 解析参数、加载配置；分派 `serve` / `init` / `session` / 顶层运行（默认进交互循环，`-p` 一次性）；配置/参数错误退出码 2，运行错误退出码 1，取消（stop）退出码 130；要跑 turn 但 providers/models 都为空时打印指引（`onboard::guidance`）并退出 2。 |
| session | `crates/oir/src/client/cli/session.rs` | `session list/show/steer/queue/stop` 的 CLI 实现：经 daemon 控制请求（list/show/steer/queue/stop）与 prompt 运行渲染；会话解析在 `cli/turn.rs::ensure_session`（默认新建；`-c` 复用该目录最近会话（`latest_session_for_cwd`）；`--session <id>` 存在续用、不存在按 id 新建）。 |
| serve | `crates/oir/src/client/cli/serve.rs` | `oir serve start|stop|restart|status`：不加载配置，直接按配置目录控制本地 daemon。 |
| interactive | `crates/oir/src/client/cli/interactive.rs` | 默认交互行式 REPL：打印 `› ` 提示符、逐行读入跑一个 turn、工具调用按终端宽度（`COLUMNS`，默认 80）折行打印 `✓ <tool> {params}`；裸 `exit` 或 EOF 退出 0；带 prompt 时先跑 prompt 再进循环。 |
| onboard | `crates/oir/src/client/cli/onboard.rs` | onboarding（`onboard/` 子模块）：`oir init` 非交互写占位模板、首次无配置的 `guidance` 指引（指向 `oir init` 与配置文档）与 `needs_onboarding`/`will_run_turn` 判定。 |
| turn | `crates/oir/src/client/cli/turn.rs` | CLI 到 Turn 的接线：本地打开 Store、恢复/创建 session、构造 `TurnParams`（max_tokens 取配置值，未设时回退模型 `maxTokens`，默认 16384；无步数上限）；`turn_limits`/`turn_max_tokens` 供 daemon 复用。 |
| daemon | `crates/oir/src/client/daemon` | 本地 Unix socket JSON-lines daemon：`proto.rs` 定义 `Request`（run/shutdown/steer/queue/stop/list/show）与 `Line`（事件/result/ack/sessions/session/error）；`connection.rs` 按连接分派；`session.rs` 保存 per-session running/steer/queue 状态，`session_control.rs` 处理 list/show/steer/queue/stop（空闲 steer/queue 启动 detached 唤醒），`session_run.rs`/`session_turn.rs` 跑多轮 turn 循环并在队列清空后结束；`shared.rs` 缓存 config/bundle/MCP/store（config 指纹含全局与项目 `peers/*.md`，目录指纹由 `bundle.rs` 的 `agents_dir_fp` 计算，bundle key 含 peer 模板与错误数量）；`server.rs` 启动时用配置目录下的 `daemon.lock` 串行化 connect 检查与 bind，并发首调只起一个 daemon，stale socket 仅在锁内确认无 live daemon 后替换；`client.rs`/`paths.rs`/`spawn.rs`/`transport.rs` 是 CLI 侧连接 daemon、socket 路径、spawn 与 JSON-lines 传输。 |

## 3. Turn 状态机

每个 Turn 由 `crates/oir/src/kernel/turn/entry.rs` 进入 `loop_impl`（`crates/oir/src/kernel/turn/loop.rs`），在调用方当前线程串行推进；工具调用按模型给出的顺序逐个执行，不做并行工具调度。完整流程如下：

1. **写入用户事件**：如果传入 prompt，先在当前 session head 追加 `user` 事件（fork 子 agent 可传 `None`，直接复用已种子的历史）。
2. **pre-hooks**：`crates/oir/src/kernel/turn/pre_hooks.rs` 在第一个 step 前执行。根 Turn 首次进入进程时触发 `session_start`；每次带 prompt 时触发 `user_prompt`，其 `block` 会把 head 退回用户事件父节点并以 `stop_reason=blocked` 结束；`context` 作为 `context` 事件注入。
3. **每个 step 的循环**（`crates/oir/src/kernel/turn/loop.rs`，无步数上限）：
   - **后台工作**：subagent job 由独立执行器（`crates/oir/src/kernel/turn/agent_executor.rs`，每 job 一条自带 runtime 的 OS 线程，全 daemon 按 `subagent_max_parallel` FIFO 槽位限流，子 runner 经 `TurnParams.session_run` seam 拿 daemon lease）运行，report 先入队 `kernel::jobs`，parent turn 在 step 边界先等本会话 notify agent job 全部结算、再经 `inject_completed` 注入 `<agent-result job-id="…" name="…" outcome="…">` `context` 事件（正文即 report 本身，转义 `<`/`>` 并标 tainted，job_id/name/outcome/path/usage 只在 payload、0 token 行；name 省略空值、限 `[A-Za-z0-9._-]{1,64}` 并落 session 行）；turn 末无 tool_calls 时 `wait_agent_jobs` 等本 session 的 notify agent job 结算后注入并继续 loop；同时 `inject_completed_peer` 把已完成的 peer job 以 `<peer-result job-id="…" name="…" outcome="…">` `context` 事件（正文即 report，转义 + tainted、usage external 只在 payload、0 token 行）写入、`take_completed` 把已完成或被杀的后台 shell job 以 `<bash-result job-id="…">` context 形式写入（带退出码与输出末尾：末 50 行 / ≤6,000 字符；notify=false 的 job 永远静默）。turn 结束前（无 tool_calls、stop hooks 之后）若本 session 还有 running 的 notify=true 后台 shell job，`wait_background_jobs` 等它完成（等事件，不轮询），完成后注入 `<bash-result job-id="…">` 并继续 loop。turn 末若无 tool_calls 且本 session 还有运行中的 peer job，`wait_peer_jobs` 等它结算（单锁快照 + notify，不轮询）后注入 `<peer-result>` 并继续 loop。turn 开头与每次注入 `<bash-result job-id="…">` 后清空本 session 的 poll 滑动窗口（`reset_poll_count`）；窗口记录 codemode 内层调用（外层 codemode 不记入窗口）；一批 tool_calls 结束后若 `poll_limit_hit`（最近 10 次工具调用内 5 次 job query）且本 session 有任一 kind 的 live notify job，不再请求模型下一步：`wait_background_jobs` 等它完成、注入 `<bash-result job-id="…">` 后继续 loop（无 running 后台 job 时永不触发；否则以 `stop_reason=poll_limit` 结束 turn）。
   - **step 内压缩与模型流**：`crates/oir/src/kernel/turn/step.rs` 从 store head path 重建可见上下文并估算 token。超过由模型 `contextWindow` 与 `maxTokens` 推导的压缩阈值（`context::threshold`，OIR-79）且 `minimal_cut` 允许裁掉前缀时，先以 `CompactMode::Cached` 压缩（见第 7 节）；随后用 `agent::build_messages` 或 `context::replay_messages` 重建消息，调用 `llm::stream_with` 流式请求模型并把 text delta 转发给回调。若请求报 overflow，则用 `CompactMode::Condensed` 再压缩并重试，最多 2 次；仍 overflow 则返回明确错误。
   - **assistant 事件**：把 `StreamResult` 追加为 `assistant` 事件，并记录本次 usage 的 tokens_in/tokens_out；payload 另带 `ttft_ms`（请求发出→首个 content/thinking delta）与 `decode_ms`（首个 delta→流结束，毫秒；没有 content/thinking delta 时缺省），不改 schema、不新增事件行。
   - **max_tokens 输出截断**：`stop_reason == max_tokens` 时进入 `crates/oir/src/kernel/turn/output_cut.rs`。本次未完成的 tool_use 全部写为“未执行”的错误 `tool_result`；同一 Turn 连续截断达到 3 次则以 `stop_reason=max_tokens` 结束；否则追加 `<output-cut>` context 提示续写并进入下一个 step（不执行本次工具调用）。
   - **无 tool_calls 结束**：进入 `crates/oir/src/kernel/turn/stop_hooks.rs`。仅当 `stop_reason=end_turn`、存在 stop hook、连续次数小于上限（8）时运行 stop hooks；返回非空 `continue` 会追加 `<stop-hook-feedback>` context 并继续下一 step。否则 drain 后台工作、发出 `TurnEnd` 事件、触发 `turn_end` notification hook，并以模型 stop_reason 结束。
   - **执行 tool_calls**：`crates/oir/src/kernel/turn/tool_calls.rs` 按顺序处理每个调用并逐个写入 `tool_result` 事件（标记 tainted）。`agent_prompt` 经 `subagent` 准备 subagent job 的 session：始终后台运行（OIR-94，无前台模式）——调用立即返回 ack（带 job_id），job 提交到独立执行器，结算时 report 先入队、于后续 step 边界以 `<agent-result job-id="…" name="…" outcome="…">` `context` 事件追加到父 session；job 按 preset（新起 job 必填）支持 fresh/fork、继承父工具、深度/并行限制，另有平级工具 `agent_steer`（只给运行中/排队中 job 以 job_id 发指令，idle 报错）与 `agent_kill`（以 job_id 终止当前 turn 为 cancelled 后可用 agent_prompt 续跑，idle 幂等；`agent_prompt` 带运行中/排队中 job_id 时报错提示改用 steer）。`codemode` 脚本内每次 `tools.<name>` 调用直接分发；脚本内 `tools.agent_prompt(input)`/`agent_steer`/`agent_kill` 经 `turn/agent_host.rs` 的 `AgentHost` 运行 detached job session（入队后台并立即返回 ack，报告后续到达），并发受 `subagent_max_parallel` 限流（FIFO 排队），不向父 store 写 `agent_spawn`/内层 `tool_result`。`peer_prompt`/`peer_steer`/`peer_kill` 经 `turn/peer_host.rs` 分发到 `kernel/peer`（完成后以 `context` 事件注入 `<peer-result job-id="…" name="…" outcome="…">`）。MCP 工具走 `mcp__<server>__<tool>`。其余内建工具走 `crates/oir/src/kernel/dispatch/tool_use.rs`：before_tool hook 可否决或改写输入，随后直接调用 `tools::execute`，执行后 after_tool hook 可替换或追加结果。

取消统一使用 `tokio_util::sync::CancellationToken`（`Scope` 封装）。step 开始、模型流等待/读取、工具执行前都会检查取消；取消会让 Turn 返回 `TurnError::Cancelled`。子 agent 使用父 token 的 `child_token`，父取消会传播到所有子任务。

## 4. 持久层：store

`crates/oir/src/kernel/store` 用 SQLite 保存事件溯源会话树，数据库文件为配置目录下的 `<config dir>/oir.db`（`--no-save` CLI flag 已随 OIR-125 移除，代码仍保留 `:memory:` 路径）。`Store` 共享单个 `rusqlite::Connection`、pending 队列与后台 flusher 线程（每 Store 一个，非 per-session），所有事件不可变；`:memory:` 每次 open 自有一份 pending 与 flusher。

- **schema 与迁移**：`crates/oir/src/kernel/store/schema.rs` 建表 `sessions`、`events`、`mcp_catalog`；`crates/oir/src/kernel/store/open.rs` 按 `PRAGMA user_version` 执行 v1–v6 迁移：v1 给 sessions 增加 parent_session/spawn_event/agent 并建索引，v6 给 sessions 增加 name 列（job 的可选名字，空串 = 无名），v2 建 `blobs` 表（hash/size/data），v3 建 `projects` 表（path/added_ns/removed），v4 给 mcp_catalog 增加 expires_ns/cache_scope/auth_hash，v5 建 `idx_sessions_cwd_created`（cwd, created_ns DESC, id DESC）供目录模式最近会话单行查询（global session 用固定 id `global`，其 `sessions.cwd` 记录上次运行的目录）。
- **事件与 head**：`crates/oir/src/kernel/store/events.rs` 的 `append` 把新事件（parent_id 指向当前 session head）缓冲进内存 pending 队列并推进内存 head；`batch.rs`/`writer.rs` 的后台 flusher 按动态 timer（min 2ms、max 50ms、step 4ms、队列深度 cap 64；深度 ≥cap 立即写）在一个 IMMEDIATE 事务中批量 INSERT 事件并逐 session 更新 `sessions.head`；`flush` 强制落盘，最后句柄 drop 时尽力 flush。`path`/`head_path`/`get_session`/`list_sessions` 合并 pending overlay 以保证 read-your-writes；`set_head` 先 flush 再移动 head（支持完整 id、前缀或 ≥4 字符后缀），从不删除事件，从而实现 rewind/分支。崩溃窗口：一轮 prompt 返回后该 turn 的事件已持久化（daemon 在 turn 结束与 `serve stop` shutdown 时 flush）；SIGKILL 只丢未 flush 的 pending（≤ max timer 延迟 / 当前未完成 turn 的事件）。
- **会话**：`crates/oir/src/kernel/store/sessions.rs` 提供 `create_session`、`get_session`（完整 id 优先、其次前缀）、`latest_session_for_cwd`（cwd 最新根会话，走索引）、`list_sessions`（只列根会话，按 `created_ns DESC, id DESC`）、`set_title`；新会话 id（root/child 共用 `Store::new_session_id`）为 `s_` + 6 base36 随机字符（8 字符，生成时按 PK 查库查重、冲突重摇，不再时间有序，前缀查找同样按 `created_ns DESC` 取最新命中）。子 agent session 通过 `parent_session`/`spawn_event`/`agent` 关联父 Turn，fork 子 session 可以把初始 head 指向父事件。
- **Blob**：`crates/oir/src/kernel/store/blobs.rs` 的 `put_blob` 以内容 SHA-256 小写十六进制为 key 去重存储，`get_blob` 按 hash 取回。

## 5. 模型层

- **catalog / 模型解析**（`crates/oir/src/kernel/catalog/mod.rs`、`crates/oir/src/kernel/config/resolve.rs`）：模型只来自显式配置——`models.<id>` → `providers.<name>`（`api` 四选一、`base_url`、`api_key` 或 `api_key_env`）→ `ModelSpec` 加 per-model caps（`reasoning`/`efforts`/`fast`/`fast_tier`）。没有 id 前缀猜测表；未知 model 报错并列出已配置的 id。`api_key_env` 指向的环境变量在发请求时读取，未设置时报 `MissingCredential`。
- **llm supervisor**（`crates/oir/src/kernel/llm/stream.rs`）：`stream_with` 接收 canonical `Request`，通过 `StreamOptions` 允许覆盖 spec、api key 与 retry policy；解析 spec 与凭据（`api_key_env` 的环境变量读取放在 blocking task），按 `WireApi` 构建请求，驱动 transport，把 SSE 事件交给对应 parser，转发 `StreamDelta`，最后发送 `Done`。每次尝试在发请求前记 `t_req`、收到首个 `Text`/`Thinking` delta 记 `t_first`、流结束记 `t_done`，把 `ttft_ms = t_first - t_req` 与 `decode_ms = t_done - t_first` 写回 `StreamResult`（重试只在无输出前发生，因此计时属于实际产出回答的那次请求）。`crates/oir/src/kernel/llm/retry.rs` 默认最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，`Retry-After` 封顶 300 s，且仅在尚未输出任何 delta 时重试；错误分类包含 retryable、overflow 与 cutoff（`crates/oir/src/kernel/llm/mod.rs`）。
- **transport**（`crates/oir/src/kernel/transport/http1/`、`sse.rs`）：自有 HTTP/1.1 流式 POST（https 套 rustls + webpki-roots）逐块喂给 `SseParser`，支持取消、连接超时 30 s、请求与空闲超时 120 s；非 2xx 响应、超时与解析失败转为带 status/retryable 的错误。
- **wire 四家**（`crates/oir/src/kernel/wire`）：
  - `crates/oir/src/kernel/wire/anthropic`：Anthropic Messages 请求构建与 SSE 解析，API version 常量 `2026-10-21`。
  - `crates/oir/src/kernel/wire/completions`：OpenAI-compatible chat completions 请求构建、消息转换、finish reason 映射与 SSE 解析。
  - `crates/oir/src/kernel/wire/responses`：OpenAI Responses（stateless，store=false）输入项转换与按 output_index 重组的 SSE 解析。
  - `crates/oir/src/kernel/wire/gemini`：Gemini generateContent（`streamGenerateContent?alt=sse`）contents 转换、schema 清理与 SSE 解析；thought signature 仅在内部保留。

## 6. 配置面

配置目录解析顺序：`$OIR_CONFIG_DIR`（非空；设置但目录不存在时报错）→ `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir`。`config.json` 与 `oir.db` 均以该目录为基准；若三个变量都不可用，数据库路径退化为相对路径 `oir/oir.db`。

共 2 层配置文件，provider / model / MCP server 全部声明在同一个 `config.json` 里：

| # | 文件 | 说明 |
|---|---|---|
| 1 | `<config dir>/config.json` | 用户层配置（trusted）；`providers`、`models` 与 `mcp` 都在这里。 |
| 2 | `<cwd>/.oir/config.json` | 项目层配置（untrusted），可覆盖普通配置键，部分 trusted-only 键会被忽略。 |

`providers.<name>` 写 `api`（`openai-compatible` / `anthropic` / `responses` / `gemini`，必填）、`base_url`（必填）与 `api_key` 或 `api_key_env` 二选一（同时给出报错）；`models.<id>` 写 `provider`（必填，须指向已定义 provider）与可选 caps `reasoning` / `efforts` / `fast` / `fast_tier`。`mcp` 键的值就是 MCP server 列表（顶层 `servers` 或 `mcpServers`），`hooks` 与 `mcp` 跨层累加，`providers` / `models` 按 key 逐项合并。

配置合并顺序为默认值 → 用户 `config.json` → 项目 `.oir/config.json` → CLI flags；模型与 base URL 没有环境变量覆盖入口。`config.json` 支持的主要键包括 model、providers、models、mcp、max_tokens、effort、fast、subagents、subagent_max_parallel、peer_max_parallel、media_read（per-kind 专用模型 map，image 指向模型 id，缺省用会话模型）与 hooks（代码保留、不在用户文档公开；`permission_mode` / `mode` / `permissions` / `write_roots` / `skills` 已删除（OIR-90），出现即报配置错误；`prompt_cache`（OIR-183：删除该键，出现即报配置错误并点名 `prompt_cache`，迁移方法为删除该键、长保留改用运行时环境变量 `PI_CACHE_RETENTION=long`、`prompt_cache_key` 改用模型级 `compat.promptCacheKeyMode`；retention 是运行时解析，没有保留配置键）、`db`、`budget_usd`、`auto_mode`、`compact_threshold`、`bash_timeout_ms`（OIR-119：blocking bash 固定 30 s，长任务用 background）、`max_steps`（OIR-141：Turn 步数不设上限）、`subagent_max_depth`（OIR-175：subagent 不可嵌套）与顶层 `base_url` 已删除，config 出现即报配置错误）。`models.<id>.compat` 有九个键：`maxTokensField`、`supportsDeveloperRole`、`supportsReasoningEffort`、`supportsUsageInStreaming`、`supportsStrictMode`、`sendSessionAffinityHeaders`、`sessionAffinityFormat`、`promptCacheKeyMode`、`supportsLongCacheRetention`（非法值报配置错误并点名 `models.<id>.compat.<field>`，未知键忽略）。Peer 模板在 `<config dir>/peers/*.md`（用户层）与 `<cwd>/.oir/peers/*.md`（项目层一律拒绝，acp 只在用户层）加载，项目同名覆盖全局且 fail-closed；两个目录都进 daemon 配置缓存指纹（扩展名大小写不敏感、跟随 symlink、悬空 symlink 也算条目）。`--no-save`、`-c` 与 `-s` 的旧语义已随 OIR-125 的 CLI 子命令化调整：默认目录模式复用该目录最近会话，`--session <id>` 续用或按该 id 新建，`--work-dir <path>` 指定本轮 cwd。



## 7. codemode 与上下文压缩

### codemode

`crates/oir/src/kernel/codemode` 使用 rquickjs（quickjs-ng，`futures` feature）。每次调用 `execute` 都新建一个 `AsyncContext`（`AsyncRuntime` 从池里取用、跑完归还：`sandbox.rs` 的 `take_runtime`/`release_runtime`），无法在调用间保留 JS 状态。脚本里的 `// __block.<name>` … `// __end__` 块由 `blocks` 模块先抽走写到 `<temp_dir>/oir-blocks-<session>/<name>`（session 取 `ToolCtx.session`，无则 `default`），脚本顶部拼上 `const blocks = …;`（含 `name`/`text`/`path`），抽取警告以 `[blocks] ` 前缀拼在输出前。JS prelude 暴露 `log(...values)`（XML 输出）、`ALL_TOOLS`（name、description、input_schema 与 Rust `tool_line()` 渲染好的 signature）、`api.get(name…)`（返回完整工具声明）/`api.search(prefixOrQuery)`（按 `mcp__<server>` 前缀或关键词列 name + 短描述）以及 `tools` 代理：普通 `tools.<name>(input)` 走 `__host_call` async 宿主桥，非对象实参按 schema 包成单必填 string 键（`crates/oir/src/kernel/codemode/input_shape.rs`），包不了则返回 `<name> expects an object like {...}` 错误；`tools.agent_prompt(input)`/`agent_steer`/`agent_kill` 与 `peer_prompt`/`peer_steer`/`peer_kill` 走 `__host_agent` 异步桥并返回 Promise（`crates/oir/src/kernel/codemode/bridge.rs`）。脚本被包进 async IIFE，因此 top-level `await` 与 `return` 可用，并由 `Promise::into_future` 驱动微任务。每次 `tools.<name>` 调用都以 `{"content": ...}` envelope 回脚本（OIR-108：所有工具结果都是 string）；脚本内 `tools.media_read` 由 turn 循环特判拦截（`crates/oir/src/kernel/turn/media_read.rs`）：数据半读图得 image block，选模型（config `media_read.image` 专用模型，否则会话模型；`caps.accepts_image()` 为 false 报错 string），再发一次新的模型请求（user 消息 = 图片 block + query 文本），把模型文本回答作为工具结果返回，永不带图。

- 限额：默认堆 64 MiB（`DEFAULT_MEMORY_LIMIT_BYTES`）、默认无墙钟上限（`Limits.timeout_ms: None`；设 `Some(ms)` 才有 deadline），并有 `CancellationToken` 中断检查；解释器在字节码之间可被中断，宿主工具调用本身不可抢占，桥在每次内层调用前后检查 deadline（设了才有）与 cancel。agent 工具立即返回 ack（job 在后台运行、报告后续到达），桥在结算时把内层调用耗时加回 deadline；设了 deadline 时 CPU 死循环按剩余 deadline 中断，否则只靠 cancellation。
- 持久化：脚本内每次 `tools.<name>` 调用直接走 `dispatch::execute_tool_use`（无权限 gate，before_tool hook 可介入）；`bridge.rs` 注册 `__host_call`/`__host_agent`（peer 三工具同样经 `__host_agent`，由 `turn/peer_host.rs` 分发）。三个 agent 工具由 `crates/oir/src/kernel/turn/agent_host.rs` 的 `AgentHost` 执行：复用 `prepare_agent_call` 的深度/subagents 校验与 `parse_spawn_request`，以 detached 模式创建 job session（父会话不写 `agent_spawn`）；job 始终后台运行：先在全 daemon FIFO 槽位（`agent_executor::acquire_slot`，`subagent_max_parallel`，可被 cancel 打断，此时不建 session、不建 job 行）等许可，拿到许可才分配 job session 并返回 ack；执行器线程跑完把 report 先入队 `kernel::jobs`，parent 在 step 边界注入 `<agent-result job-id="…" name="…" outcome="…">` `context` 事件。codemode 不能递归调用自己，`then` 也不能当作工具名。只有外层 `tool_result` 写入 store，内层结果只回传给脚本。
- 输出格式：`log(..)` 渲染的 `<log>` XML 块（每个 key 一个标签，嵌套对象嵌套、数组重复 `<item>`、值做 XML 转义），脚本 `return` 值也走 `log()`；无输出时显示占位提示。
- system prompt 拼装：root turn 依次为 base preamble（5 句，含简洁回复与列出读写文件路径）→ `<codemode>` 段（prose 头 Tool surface / Results / Output / Batching / Background jobs / Verify narrowly, gate once / Reuse, don't redo / Raw text blocks / Tool lookup）→ `append_system_prompt` → `<project_context>` → `<cwd>`（本次 turn 的工作目录绝对路径，取自 `ToolCtx.cwd`，放末尾因为 cwd 可能变动、不扰动前缀缓存）；root 不再渲染 `<rules>` 段；`<cwd>` 与 `<project_context>` 仅 root 有，worker 子会话仍是 base → worker `<codemode>` 段；同一 turn 内各段字节稳定，保持 prompt cache 前缀；`<codemode>` 段不再内联 TS 签名、无 16KB 预算：每个可达非 MCP 工具一行 `name — 短描述`（description 第一句，排除 `codemode` 自身），MCP 工具按 `mcp__<server>` 收在 `- **MCP Servers**` 段，签名由脚本里 `api.get(name)` 按需取（`ALL_TOOLS` 带 signature）。
- `<project_context>`（`crates/oir/src/kernel/turn/project_context.rs`，照 pi `resource-loader.js` / `renderProjectContext`）：每层目录按 `AGENTS.override.md` → `AGENTS.md` → `AGENTS.MD` → `CLAUDE.md` → `CLAUDE.MD` 取第一个普通文件（读前去 BOM），从 cwd 向上到根继承，配置目录（`config_dir_from`）里的全局文件排最前；嵌套 linked worktree 遮蔽的主仓库同名文件跳过；渲染为 `<project_context>` 包住 `Project-specific instructions and guidelines:` 与 `<project_instructions path="…">` 块（空行分隔），无文件则整段不出现，读失败/非 UTF-8 跳过该文件。
- 报告落盘（OIR-117）：subagent job 结束都由 `subagent::write_report` 写 `<temp_dir>/oir/agent-<8hex>-report.md`，`context` 结果事件 payload 带 `path`（report 文件路径），父会话消息只渲染 `<agent-result …>` 正文（无 `report:` 路径行，路径只在 payload）；旧会话的 `agent_report` 渲染仍保留 `report: <path>` 行；根 agent 在一轮 prompt 结束时只为 JSON/stream-json 结果写最终 assistant 文本（text 模式跳过写盘），JSON 结果对象（CLI 与 daemon proto）带 `report_path`。

### compact

`crates/oir/src/kernel/context` 负责上下文估算与压缩。压缩阈值由模型 `contextWindow` 与 `maxTokens` 推导（`context::threshold`，OIR-79）：先为输出预留 `maxTokens`，窗口 < 512k 时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口未知 (0) 时不压缩。估算优先采用最近一次 assistant 事件报告的实际 usage（tokens_in + tokens_out）作为锚点，再加其后事件的字节估算（约 4 字节/token 加每事件开销），没有锚点时逐事件求和。压缩后可见上下文由最新 `compaction` 事件的 `keep_from` 指针决定（summary + 保留前缀之后的切片）。

- **Cached 模式**：复用当前 system prompt、工具列表与历史消息，把分节压缩指令 `COMPACTION_PROMPT` 作为 user 文本追加，摘要输出预算 32,000 tokens（`SUMMARY_MAX_TOKENS`）。触发条件为 step 开始时估算达到阈值，且 `minimal_cut` 表明至少可以裁掉一个消息边界。
- **Condensed 模式**：用于历史已经无法重发（request overflow）的情况。构造一段裁剪后的纯文本 transcript：长消息与工具输出截断、省略 reasoning、按预算从最旧条目开始省略并保留上一份摘要；以 `CONDENSED_SYSTEM` 为 system、不携带工具列表。step 内 overflow 最多重试 2 次，并把压缩请求上限压到当前请求估算的一半；Cached 压缩本身遇到 overflow 也会改用 Condensed。
- **事件与回放**：压缩结果写成 `compaction` 事件，payload 包含 summary、keep_from、replaced_tokens、mode、user_messages、files 与 usage。后续消息重建时 `replay_messages` 渲染 `<conversation-summary>` 用户消息并与可见切片合并；若摘要因 max_tokens 被截断会追加截断标记。保留预算为 `KEEP_TOKENS`（20,000）与阈值/8、估算值/4 三者取小。

## 8. hooks 与工具分发

`crates/oir/src/kernel/dispatch/tool_use.rs` 的 `execute_tool_use` 按「工具解析 → before_tool hooks → `tools::execute` → after_tool hooks」执行内建工具（无权限 gate，OIR-90）：未知工具返回带可用工具列表的错误；before_tool hook 返回 `deny` 时不执行工具、直接回 `blocked by hook policy: …`，返回 `input` 时用改写后的输入执行；`process` 调用与取消 token 竞速；after_tool hook 可替换 `content` 或用 `append` 追加（payload 里的 content 经 `truncate_middle` 截到 64 KiB）。MCP 工具走 `crates/oir/src/kernel/dispatch/mcp.rs` 的 `execute_mcp_tool_use`。

hooks 本身在 `crates/oir/src/kernel/hooks`：六个生命周期事件 session_start / user_prompt / before_tool / after_tool / stop / notification；每个 hook 收到事件 JSON payload（stdin）与 `OIR_HOOK_EVENT`/`OIR_SESSION_ID`/`OIR_TOOL_NAME`/`OIR_FILE`/`OIR_MESSAGE` 环境变量，回答 JSON 对象里的 `context`/`block`/`deny`/`input`/`content`/`append`/`continue` 字段；退出码 0 成功（非 JSON stdout 变成 session_start/user_prompt 的 context）、2 阻断（拒绝工具/阻断 prompt/stop 把 stderr 回给模型续跑）、其他只记 notice 并忽略；stop 的 `continue` 最多 8 次（`MAX_STOP_CONTINUES`）；hooks 代码与测试保留，但不在用户文档公开。
