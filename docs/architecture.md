# oir 架构（当前实现）

本文描述 `crates/oir/src` 的当前代码结构，对应 split 后的真实模块图。入口在 `crates/oir/src/main.rs`（调用 `client::cli::run`），库根 `crates/oir/src/lib.rs` 只导出 `client`、`kernel`、`tools` 三层；特性地图见 `docs/features/map.ts`。

## 1. 三层与依赖方向

| 层 | 路径 | 职责 |
|---|---|---|
| client | `crates/oir/src/client/cli` | 解析 CLI 参数、加载配置与 skills/commands、驱动一次性的 headless Turn，并渲染输出格式。 |
| kernel | `crates/oir/src/kernel` | Turn 状态机、配置、事件存储、模型调用、工具分发、权限 gate、hooks、MCP、codemode、子 agent 等核心能力。 |
| tools | `crates/oir/src/tools` | 内建工具实现与工具注册表：文件读写/编辑、bash、后台进程、输出截断。 |

依赖方向为 `crates/oir/src/client/cli` → `crates/oir/src/kernel` → `crates/oir/src/tools`。`crates/oir/src/kernel` 与 `crates/oir/src/tools` 不得引用 `crate::client`，由 `scripts/check.sh` 的 boundary stage 强制检查。三层之间通过 `ToolCtx`、`ToolOutput`、`ToolClass` 等纯数据类型交互。

**Cargo features（lite 构建）**：`crates/oir/Cargo.toml` 的 `default = ["tls", "image"]`（默认行为不变）。关掉 `tls` 时只走自有 `http1` 客户端，https 请求与 MCP HTTP transport 返回明确错误（不 panic）；关掉 `image` 时 `read` 把图片按 omitted 文本返回。lite 构建用 `cargo build --no-default-features`（也可只关其一：`--no-default-features --features tls` / `--features image`）。

## 2. 模块表

### 2.1 kernel

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| agent | `crates/oir/src/kernel/agent` | 从 store 的 head path 重建 canonical 消息列表（`build_messages`），定义 user/assistant 事件 payload（`user_payload`、`assistant_payload`）与 system prompt/tool defs（`system_prompt`、`system_prompt_with_skills`、`tool_defs`）。 |
| catalog | `crates/oir/src/kernel/catalog/mod.rs` | 模型类型定义：`WireApi`（四家 wire）、`ModelSpec`（`WireApi`、`base_url`、凭据）、`ModelCaps`（reasoning/efforts/fast/fast_tier）与 `CatalogError`；模型只来自显式配置（`Config::resolve_model`），不按 id 前缀猜。 |
| codemode | `crates/oir/src/kernel/codemode` | rquickjs sandbox；`execute` 每次新建 `AsyncRuntime`/`AsyncContext`，普通工具走同步宿主桥、`tools.agent` 走 async 桥并顺延 deadline、并发由 `turn/agent_slots.rs` 限流；`Limits` 默认 64 MiB 堆与 60 s 墙钟；`support` 提供 JS prelude 与 `[codemode: ...]` 输出尾。 |
| commands | `crates/oir/src/kernel/commands` | 自定义 Markdown slash command 模板；`CommandSet::load` 从用户/项目目录递归加载，`expand` 替换 `$ARGUMENTS`/`$1..$9`，子目录形成 `dir:name`。 |
| config | `crates/oir/src/kernel/config` | 分层配置加载；`load` 按默认→用户 config→项目 config→CLI 合并，`config_dir_from` 解析配置目录；`providers`/`resolve` 解析显式 provider/model 声明，类型与逐键应用在 `types`/`apply`。 |
| context | `crates/oir/src/kernel/context` | token 估算与压缩决策；`visible`/`minimal_cut`/`choose_cut`/`keep_budget` 选择保留切片，`compaction_request`/`replay_messages` 生成与回放摘要。 |
| dispatch | `crates/oir/src/kernel/dispatch` | 工具分发；`execute_tool_use` 依次做工具解析→before_tool hooks→gate→execute→after_tool hooks，`execute_mcp_tool_use` 走 MCP，`load_gate_ctx` 读取 config 中的权限规则。 |
| gate | `crates/oir/src/kernel/gate` | 能力门唯一权限决策点；`check` 按硬限制→规则（deny > ask > allow）→权限模式返回 `Verdict`；`GateCtx`、`canonical_path`、`is_protected`、`is_sensitive`。 |
| hooks | `crates/oir/src/kernel/hooks` | 六个生命周期事件 session_start / user_prompt / before_tool / after_tool / stop / notification；`run_hooks` 合并 plugin 与 shell hook 答案，`notify` 触发通知事件，`HookSpec`/`HookCtx`/`HookEvent` 定义模型。 |
| llm | `crates/oir/src/kernel/llm` | LLM supervisor；`stream_with` 解析模型与凭据、按 wire 构请求、驱动 transport/parser、转发 delta 并收尾；`RetryPolicy` 最多 8 次，仅在任何输出 delta 之前重试；`Request`/`StreamResult`/`ToolCallAccum`/`Usage`。 |
| mcp | `crates/oir/src/kernel/mcp` | MCP 客户端；解析 config.json 的 `mcp` 键，支持 stdio 与 HTTP 两种 transport（HTTP 需 `tls` feature），`Supervisor::connect` 建立启动时的工具 catalog 快照，并提供 tools/resources/prompts 调用与渲染。 |
| rules | `crates/oir/src/kernel/rules` | allow/ask/deny 权限规则；`Rules::add_config`/`decide`/`decide_reviewed`，`parse` 解析 `tool` 或 `tool(spec)`，shell 复合命令逐段匹配且含命令替换不放行 allow，路径用 `globset` 匹配，`suggest` 生成“always allow”规则。 |
| scope | `crates/oir/src/kernel/scope.rs` | `Scope` 包装 `CancellationToken`；`root`/`child`/`child_token`，父取消传播到所有子孙，子取消不影响父子或兄弟。 |
| skills | `crates/oir/src/kernel/skills` | `SKILL.md` frontmatter 注册表；`Skills::load` 按根目录顺序加载（同名后者覆盖），`prompt_section` 输出 name/description/path，`render`/`expand_slash` 展开 `/name` 及文件清单。 |
| store | `crates/oir/src/kernel/store` | SQLite 事件溯源树；`Store::open` 建表并执行 user_version v1–v4 迁移，`append` 插入事件并原子移动 head，`path`/`head_path`/`set_head` 读取或移动 head，`put_blob`/`get_blob` 按 SHA-256 去重。 |
| subagent | `crates/oir/src/kernel/subagent` | 子 agent profile 与 spawn 准备；唯一内置 worker 类型（继承父工具与权限，max_steps 50，默认 fresh，不派生子 agent）、`Limits`（默认 max_parallel=20、max_depth=1；`subagents` 支持 on/explicit/off），`prepare_spawn` 建子 session（fresh/fork、可选 git worktree 与 background），`report_payload` 生成报告事件；child 复用父 `GateCtx` 与进程级共享的 worker tool defs。 |
| transport | `crates/oir/src/kernel/transport` | HTTP + SSE；`post_stream` 对 http:// 走自有 http1 客户端，对 https 走 reqwest 流式 POST（`tls` feature，默认开；连接超时 30 s、请求与空闲超时 120 s、可取消），`SseParser` 增量解析 event/data 行并忽略无 data 事件。 |
| turn | `crates/oir/src/kernel/turn` | Turn 状态机；入口 `run_turn`/`run_turn_with_events_mcp`，公开 `TurnParams`/`TurnOutcome`/`TurnEvent`/`TurnError`；子步骤位于 `loop`/`step`/`compact`/`pre_hooks`/`stop_hooks`/`output_cut`/`tool_calls`/`subagent`/`setup`/`entry`。 |
| types | `crates/oir/src/kernel/types.rs` | 共享词表：`ToolClass`、`Decision`、`Verdict`、`PermissionMode`（ask/auto/yolo/read-only）与事件 `kind` 常量（user/assistant/tool_result/compaction/context/steer/title）。 |
| wire | `crates/oir/src/kernel/wire` | 四家 wire adapter 的统一入口；`select` 按 `ModelSpec.wire` 选择，`build` 构造请求；具体实现在 `anthropic`、`completions`、`responses`、`gemini` 子模块。 |

### 2.2 tools

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| mod | `crates/oir/src/tools/mod.rs` | 工具注册表公开 API：`specs` 按稳定顺序返回内建工具描述，`execute` 执行本地工具并按需截断/落盘输出；共享 `ToolSpec`/`ToolOutput`/`ToolCtx`/`FileChange`。 |
| files | `crates/oir/src/tools/files` | read（文本按行、目录列表）、write（创建/覆盖并建父目录）、edit（精确替换，默认要求唯一匹配）、bash（cwd 内执行、合并 stdout/stderr、超时杀进程组）；路径解析、输出捕获与大文本快照。 |
| shell | `crates/oir/src/tools/shell` | 后台 shell job 注册表（最多 64 个）与 process 工具；每个 job 独立进程组、stdout/stderr 合并到有界捕获，waiter 线程回收并记录 running/completed/killed；process 支持 list/status/kill。 |

`tools::specs` 广告的工具面为 read/write/edit/bash/process/agent/codemode/list_mcp_resources/read_mcp_resource；其中 agent、codemode 与 MCP 工具由 Turn 循环（`crates/oir/src/kernel/turn/tool_calls.rs`）分发，直接调用 `tools::execute` 会返回提示错误。本地工具输出超过 `MAX_OUTPUT`（30,000 字节）时由 `crates/oir/src/tools/output.rs` 保存完整文件并返回预览。

### 2.3 client

| 模块 | 路径 | 职责与关键入口 |
|---|---|---|
| cli | `crates/oir/src/client/cli/mod.rs` | CLI 入口，公开 `run` 与参数类型；模块内按 `args`/`prompt`/`run`/`turn` 拆分。 |
| args | `crates/oir/src/client/cli/args.rs` | clap 参数定义：`-p/--print`、`--prompt-file`、`-m/--model`、`-s/--session`、`-c/--continue`、`--read-only`、`-y/--yes`、`--yolo`、`--output-format`、`--file`、`--no-save`、`--effort`、`--fast`，以及冲突校验与 `CliOverrides` 映射。 |
| prompt | `crates/oir/src/client/cli/prompt.rs` | prompt 文件/stdin（16 MiB 上限）与 --file 附件（1 MiB、拒绝二进制）；加载 custom commands、展开 slash 命令、选择命令固定模型并把附件前缀与主体重新拼接。 |
| run | `crates/oir/src/client/cli/run.rs` | 解析参数、加载配置；处理 headless `/skills` 列表，或在 current_thread runtime 上执行 `run_once`；配置/参数错误退出码 2，运行错误退出码 1；交互模式尚未接线。 |
| turn | `crates/oir/src/client/cli/turn.rs` | CLI 到 Turn 的接线：打开 Store、恢复/创建 session、加载 skills、连接 MCP Supervisor、构造 `TurnParams`（默认 max_steps=200、max_tokens=64_000）、执行 Turn，并输出 text / json / stream-json 事件与最终 result。 |

## 3. Turn 状态机

每个 Turn 由 `crates/oir/src/kernel/turn/entry.rs` 进入 `loop_impl`（`crates/oir/src/kernel/turn/loop.rs`），在调用方当前线程串行推进；工具调用按模型给出的顺序逐个执行，不做并行工具调度。完整流程如下：

1. **写入用户事件**：如果传入 prompt，先在当前 session head 追加 `user` 事件（fork 子 agent 可传 `None`，直接复用已种子的历史）。
2. **pre-hooks**：`crates/oir/src/kernel/turn/pre_hooks.rs` 在第一个 step 前执行。根 Turn 首次进入进程时触发 `session_start`；每次带 prompt 时触发 `user_prompt`，其 `block` 会把 head 退回用户事件父节点并以 `stop_reason=blocked` 结束；`context` 作为 `context` 事件注入。
3. **每个 step 的循环**（`crates/oir/src/kernel/turn/loop.rs`，step 上限默认 200）：
   - **drain 后台工作**：`crates/oir/src/kernel/turn/subagent.rs` 的 `drain_background` 在 step 边界最多按 `max_parallel`（FIFO）运行排队中的后台子 agent，并把 `agent_report` 追加到父 session；同时 `take_completed` 把已完成或被杀的后台 shell job 以 `<harness-note>` context 形式写入。
   - **step 内压缩与模型流**：`crates/oir/src/kernel/turn/step.rs` 从 store head path 重建可见上下文并估算 token。超过由模型 `contextWindow` 与 `maxTokens` 推导的压缩阈值（`context::threshold`，OIR-79）且 `minimal_cut` 允许裁掉前缀时，先以 `CompactMode::Cached` 压缩（见第 7 节）；随后用 `agent::build_messages` 或 `context::replay_messages` 重建消息，调用 `llm::stream_with` 流式请求模型并把 text delta 转发给回调。若请求报 overflow，则用 `CompactMode::Condensed` 再压缩并重试，最多 2 次；仍 overflow 则返回明确错误。
   - **assistant 事件**：把 `StreamResult` 追加为 `assistant` 事件，并记录本次 usage 的 tokens_in/tokens_out。
   - **max_tokens 输出截断**：`stop_reason == max_tokens` 时进入 `crates/oir/src/kernel/turn/output_cut.rs`。本次未完成的 tool_use 全部写为“未执行”的错误 `tool_result`；同一 Turn 连续截断达到 3 次（或已用尽 max_steps）则以 `stop_reason=max_tokens` 结束；否则追加 `<harness-note>` context 提示续写并进入下一个 step（不执行本次工具调用）。
   - **无 tool_calls 结束**：进入 `crates/oir/src/kernel/turn/stop_hooks.rs`。仅当 `stop_reason=end_turn`、存在 stop hook、连续次数小于上限（8）且仍有 step 预算时运行 stop hooks；返回非空 `continue` 会追加 `<stop-hook-feedback>` context 并继续下一 step。否则 drain 后台工作、发出 `TurnEnd` 事件、触发 `turn_end` notification hook，并以模型 stop_reason 结束。
   - **执行 tool_calls**：`crates/oir/src/kernel/turn/tool_calls.rs` 按顺序处理每个调用并逐个写入 `tool_result` 事件（标记 tainted）。`agent` 经 `subagent` 准备子 session：前台 child 立即在当前循环内递归运行并只回传最终报告，后台 child 入队等待后续 step 的 drain；子 session 为单一 worker 类型，支持 fresh/fork、继承父工具与权限、深度/并行限制及可选 worktree。`codemode` 外层按 Meta gate 检查后执行脚本，脚本内每次 `tools.<name>` 调用再单独过 gate；脚本内 `tools.agent(input)` 经 `turn/agent_host.rs` 的 `AgentHost` 异步运行 detached 前台子 session（或入队 background），并发受 `subagent_max_parallel` 限流（FIFO 排队），不向父 store 写 `agent_spawn`/内层 `tool_result`。MCP 工具走 `mcp__<server>__<tool>`，resources 工具走 list/read 专用入口。其余内建工具走 `crates/oir/src/kernel/dispatch/tool_use.rs`：before_tool hook 可否决或改写输入，gate 给出 allow 才执行，执行后 after_tool hook 可替换或追加结果；Deny/Ask/Review 都转为错误 `tool_result`（headless 没有交互审批或 reviewer）。
4. **max_steps 用尽**：drain 后台工作，触发 `turn_end` notification hook，并以 `stop_reason=max_steps` 结束。

取消统一使用 `tokio_util::sync::CancellationToken`（`Scope` 封装）。step 开始、模型流等待/读取、工具执行前都会检查取消；取消会让 Turn 返回 `TurnError::Cancelled`。子 agent 使用父 token 的 `child_token`，父取消会传播到所有子任务。

## 4. 持久层：store

`crates/oir/src/kernel/store` 用 SQLite 保存事件溯源会话树，数据库文件为配置目录下的 `<config dir>/oir.db`；`--no-save` 时使用内存库 `:memory:`。`Store` 共享单个 `rusqlite::Connection`、pending 队列与后台 flusher 线程（每 Store 一个，非 per-session），所有事件不可变；`:memory:`（`--no-save`）每次 open 自有一份 pending 与 flusher。

- **schema 与迁移**：`crates/oir/src/kernel/store/schema.rs` 建表 `sessions`、`events`、`mcp_catalog`；`crates/oir/src/kernel/store/open.rs` 按 `PRAGMA user_version` 执行 v1–v4 迁移：v1 给 sessions 增加 parent_session/spawn_event/agent 并建索引，v2 建 `blobs` 表（hash/size/data），v3 建 `projects` 表（path/added_ns/removed），v4 给 mcp_catalog 增加 expires_ns/cache_scope/auth_hash。
- **事件与 head**：`crates/oir/src/kernel/store/events.rs` 的 `append` 把新事件（parent_id 指向当前 session head）缓冲进内存 pending 队列并推进内存 head；`batch.rs`/`writer.rs` 的后台 flusher 按动态 timer（min 2ms、max 50ms、step 4ms、队列深度 cap 64；深度 ≥cap 立即写）在一个 IMMEDIATE 事务中批量 INSERT 事件并逐 session 更新 `sessions.head`；`flush` 强制落盘，最后句柄 drop 时尽力 flush。`path`/`head_path`/`get_session`/`list_sessions` 合并 pending overlay 以保证 read-your-writes；`set_head` 先 flush 再移动 head（支持完整 id、前缀或 ≥4 字符后缀），从不删除事件，从而实现 rewind/分支。崩溃窗口：`-p` 返回后该 turn 的事件已持久化（daemon 在 turn 结束与 `serve stop` shutdown 时 flush）；SIGKILL 只丢未 flush 的 pending（≤ max timer 延迟 / 当前未完成 turn 的事件）。
- **会话**：`crates/oir/src/kernel/store/sessions.rs` 提供 `create_session`、`get_session`（完整 id 优先、其次前缀）、`list_sessions`（只列根会话）、`set_title`。子 agent session 通过 `parent_session`/`spawn_event`/`agent` 关联父 Turn，fork 子 session 可以把初始 head 指向父事件。
- **Blob**：`crates/oir/src/kernel/store/blobs.rs` 的 `put_blob` 以内容 SHA-256 小写十六进制为 key 去重存储，`get_blob` 按 hash 取回。

## 5. 模型层

- **catalog / 模型解析**（`crates/oir/src/kernel/catalog/mod.rs`、`crates/oir/src/kernel/config/resolve.rs`）：模型只来自显式配置——`models.<id>` → `providers.<name>`（`api` 四选一、`base_url`、`api_key` 或 `api_key_env`）→ `ModelSpec` 加 per-model caps（`reasoning`/`efforts`/`fast`/`fast_tier`）。没有 id 前缀猜测表；未知 model 报错并列出已配置的 id。`api_key_env` 指向的环境变量在发请求时读取，未设置时报 `MissingCredential`。
- **llm supervisor**（`crates/oir/src/kernel/llm/stream.rs`）：`stream_with` 接收 canonical `Request`，通过 `StreamOptions` 允许覆盖 spec、api key 与 retry policy；解析 spec 与凭据（`api_key_env` 的环境变量读取放在 blocking task），按 `WireApi` 构建请求，驱动 transport，把 SSE 事件交给对应 parser，转发 `StreamDelta`，最后发送 `Done`。`crates/oir/src/kernel/llm/retry.rs` 默认最多 8 次尝试，指数退避从 1 s 起、封顶 60 s，`Retry-After` 封顶 300 s，且仅在尚未输出任何 delta 时重试；错误分类包含 retryable、overflow 与 cutoff（`crates/oir/src/kernel/llm/mod.rs`）。
- **transport**（`crates/oir/src/kernel/transport/post.rs`、`crates/oir/src/kernel/transport/sse.rs`）：reqwest 流式 POST 逐块喂给 `SseParser`，支持取消、连接超时 30 s、请求与空闲超时 120 s；非 2xx 响应、超时与解析失败转为带 status/retryable 的错误。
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
| 1 | `<config dir>/config.json` | 用户层配置（trusted）；`providers`、`models`、`mcp` 与 permissions 规则都在这里。 |
| 2 | `<cwd>/.oir/config.json` | 项目层配置（untrusted），可覆盖普通配置键，部分 trusted-only 键会被忽略。 |

`providers.<name>` 写 `api`（`openai-compatible` / `anthropic` / `responses` / `gemini`，必填）、`base_url`（必填）与 `api_key` 或 `api_key_env` 二选一（同时给出报错）；`models.<id>` 写 `provider`（必填，须指向已定义 provider）与可选 caps `reasoning` / `efforts` / `fast` / `fast_tier`。`mcp` 键的值就是 MCP server 列表（顶层 `servers` 或 `mcpServers`），`hooks` 与 `mcp` 跨层累加，`providers` / `models` 按 key 逐项合并。

配置合并顺序为默认值 → 用户 `config.json` → 项目 `.oir/config.json` → CLI flags；模型、base URL 与权限模式没有环境变量覆盖入口。`config.json` 支持的主要键包括 model、providers、models、mcp、permission_mode（别名 mode）、max_steps、max_tokens、bash_timeout_ms、write_roots、effort、fast、prompt_cache、subagents、subagent_max_parallel、subagent_max_depth、hooks、skills 与 permissions（permissions 由 `crates/oir/src/kernel/dispatch/gate_ctx.rs` 读取；用户层 trusted、项目层 untrusted，坏规则会中止启动；`db`、`budget_usd`、`auto_mode`、`compact_threshold` 与顶层 `base_url` 已删除，config 出现即报配置错误）。`--no-save` 把数据库设为 `:memory:`，且不能与 `-c` 或 `-s` 同时使用。

**commands 目录**：`<config dir>/commands` 先加载，`<cwd>/.oir/commands` 后加载并覆盖同名命令。`review.md` → `/review`，子目录 `git/commit.md` → `/git:commit`；命令名限 `[a-z0-9_-]` 与作为子目录分隔的 `:`，`compact` 与 `skills` 为保留名；文件上限 1 MiB、目录递归深度上限 4；frontmatter 支持 description、argument-hint、model，正文模板中 `$ARGUMENTS` 为整串参数、`$1..$9` 为空白分词（引号分组），无占位符时自动追加参数。

**skills 目录**：搜索顺序为 `~/.agents/skills`、`<config dir>/skills`、`<cwd>/.agents/skills`、`<cwd>/.oir/skills`，最后是配置 `skills.roots` 追加的目录；同名 skill 后者覆盖前者。每个 skill 是含 `SKILL.md` 的目录（上限 1 MiB；frontmatter 的 name 缺失时用目录名，description 必填），无效 skill 记录到 issues 并跳过。`skills.shared_roots=false` 可关闭两处 `.agents` 根，`skills.exclude` 按名称屏蔽。系统提示只注入 name/description/SKILL.md 路径；`/name` 展开时渲染正文与 skill 目录下的文件清单。

## 7. codemode 与上下文压缩

### codemode

`crates/oir/src/kernel/codemode` 使用 rquickjs（quickjs-ng，`futures` feature）。每次调用 `execute` 都新建一个 `AsyncRuntime` 与 `AsyncContext`，无法在调用间保留 JS 状态。JS prelude 暴露 `console`（映射到日志）、`text(v)`、`ALL_TOOLS`（内建工具名与描述）以及 `tools` 代理：普通 `tools.<name>(input)` 与 `tools.call(name, input)` 走同步 `__host_call` 宿主桥；`tools.agent(input)` 与 `tools.call("agent", input)` 走 `__host_agent` 异步桥并返回 Promise（`crates/oir/src/kernel/codemode/bridge.rs`）。脚本被包进 async IIFE，因此 top-level `await` 与 `return` 可用，并由 `Promise::into_future` 驱动微任务。

- 限额：默认堆 64 MiB（`DEFAULT_MEMORY_LIMIT_BYTES`）、墙钟 60 s（`DEFAULT_TIMEOUT_MS`），并有 `CancellationToken` 中断检查；解释器在字节码之间可被中断，同步宿主工具调用本身不可抢占，桥在每次内层调用前后检查 deadline/cancel。异步 `tools.agent` 等 child 的时长在结算时加回 deadline，不消耗脚本自己的 60 s 预算；CPU 死循环仍按剩余 deadline 中断。
- 权限与持久化：外层 codemode 调用按 `ToolClass::Meta` 过 gate；脚本内每次 `tools.<name>` 调用都单独走 `dispatch::execute_tool_use` 再过一次 gate；`bridge.rs` 注册 `__host_call`/`__host_agent`。`tools.agent` 由 `crates/oir/src/kernel/turn/agent_host.rs` 的 `AgentHost` 执行：复用 `prepare_agent_call` 的 gate/深度/subagents 校验与 `parse_spawn_request`，以 detached 模式创建子 session（父会话不写 `agent_spawn`，只回传最终报告），`background: true` 立即返回 ack 并在 step 边界由既有 `drain_background` 追加 `agent_report`。`turn/agent_slots.rs` 用每个 turn 的 `subagent_max_parallel` 做 FIFO 信号量限流，超出上限的调用排队等待，只有拿到许可才分配 child session/worktree。codemode 不能递归调用自己，`then` 也不能当作工具名。只有外层 `tool_result` 写入 store，内层结果只回传给脚本。
- 输出格式：每行 console 日志，随后是 `→ ` 前缀的 text/return 行；无输出时显示占位提示；末尾固定一行 `[codemode: N tool call(s), heap X KiB]`。

### compact

`crates/oir/src/kernel/context` 负责上下文估算与压缩。压缩阈值由模型 `contextWindow` 与 `maxTokens` 推导（`context::threshold`，OIR-79）：先为输出预留 `maxTokens`，窗口 < 512k 时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口未知 (0) 时不压缩。估算优先采用最近一次 assistant 事件报告的实际 usage（tokens_in + tokens_out）作为锚点，再加其后事件的字节估算（约 4 字节/token 加每事件开销），没有锚点时逐事件求和。压缩后可见上下文由最新 `compaction` 事件的 `keep_from` 指针决定（summary + 保留前缀之后的切片）。

- **Cached 模式**：复用当前 system prompt、工具列表与历史消息，把分节压缩指令 `COMPACTION_PROMPT` 作为 user 文本追加，摘要输出预算 32,000 tokens（`SUMMARY_MAX_TOKENS`）。触发条件为 step 开始时估算达到阈值，且 `minimal_cut` 表明至少可以裁掉一个消息边界。
- **Condensed 模式**：用于历史已经无法重发（request overflow）的情况。构造一段裁剪后的纯文本 transcript：长消息与工具输出截断、省略 reasoning、按预算从最旧条目开始省略并保留上一份摘要；以 `CONDENSED_SYSTEM` 为 system、不携带工具列表。step 内 overflow 最多重试 2 次，并把压缩请求上限压到当前请求估算的一半；Cached 压缩本身遇到 overflow 也会改用 Condensed。
- **事件与回放**：压缩结果写成 `compaction` 事件，payload 包含 summary、keep_from、replaced_tokens、mode、user_messages、files 与 usage。后续消息重建时 `replay_messages` 渲染 `<conversation-summary>` 用户消息并与可见切片合并；若摘要因 max_tokens 被截断会追加截断标记。保留预算为 `KEEP_TOKENS`（20,000）与阈值/8、估算值/4 三者取小。

## 8. 权限 gate、规则与 hooks

- **gate**（`crates/oir/src/kernel/gate/check.rs`）：`check(ctx, class, name, input)` 先应用硬限制（read-only 拒绝写/shell/MCP；受保护敏感目录拒绝读写；路径先规范化并解析最长存在前缀的符号链接以阻止逃逸），再按规则 deny > ask > allow 覆盖默认权限模式决策。write 默认受 `GateCtx.write_roots` 约束（`GateCtx::new` 默认只把 cwd 加入写根）；Auto 模式允许写根内非受保护写、其他高风险调用返回 Review；Ask 模式读自动允许，写/shell/MCP 返回拒绝（错误 tool_result）；Yolo 全放行（硬限制和 deny 仍生效）。headless dispatch 没有 prompter/reviewer，Ask 与 Review 都返回带原因的错误 tool_result。
- **rules**（`crates/oir/src/kernel/rules`）：规则写作 `tool` 或 `tool(spec)`，tool 可用 `*` 通配；shell 规格支持 `*` 通配与尾部 ` *` 裸前缀，复合命令拆成多段，allow 必须覆盖每段且不能含命令替换/重定向，任一段命中 deny 整条拒绝；路径规格用 `globset` 匹配（相对路径按 cwd 展开，接受绝对路径与 `~/`）；web_fetch 规则支持 `domain:host`（工具本身未实现，仅保留规则名）；其他工具按工具名匹配。`decide_reviewed` 在 Auto 模式忽略宽泛 shell allow，避免绕过 reviewer 接口。
- **hooks**（`crates/oir/src/kernel/hooks`）：六个事件接收 JSON payload 于 stdin，并通过 `OIR_HOOK_EVENT`、`OIR_SESSION_ID`、`OIR_TOOL_NAME`、`OIR_FILE`、`OIR_MESSAGE` 等环境变量传上下文。exit 0 为成功（非 JSON stdout 在 session_start/user_prompt 作为 context），exit 2 表示阻断/继续工作，其他退出码转为 notice 并忽略；答案对象可含 context、block/deny、input、content、append、continue。项目共享 hook 只有在 trusted allow 规则、yolo 模式等批准下才运行。
- **dispatch**（`crates/oir/src/kernel/dispatch/tool_use.rs`）：未知工具名返回带可用工具列表的错误；before_tool hook 可以 deny 或重写 input；gate Allow 后调用 `tools::execute`；after_tool hook 可替换 content 或追加 `[after_tool hook]` 文本；Ask/Review 会触发 approval notification hook 并返回阻断结果。

## 9. Lints 与门禁

- **workspace lints**：根 `Cargo.toml` 的 `[workspace.lints.rust]` 设置 `unsafe_code = "deny"`；`[workspace.lints.clippy]` 对 `unwrap_used`、`expect_used`、`panic`、`todo`、`unimplemented`、`dbg_macro`、`undocumented_unsafe_blocks`、`mem_forget` 设为 deny，`pedantic` 设为 warn（priority -1），并显式 allow `doc_markdown`、`must_use_candidate`、`missing_errors_doc`、`too_many_lines`、`format_push_string`、`assigning_clones`、`wildcard_imports`。`crates/oir/Cargo.toml` 通过 `[lints] workspace = true` 继承。
- **测试豁免与 unsafe 白名单**：`crates/oir/src/lib.rs` 用 `#![cfg_attr(test, allow(...))]` 在测试构建放开 unwrap/expect/panic/todo/unimplemented/dbg_macro/mem_forget。源码中仅有两处显式 SAFETY/allow unsafe：`crates/oir/src/kernel/codemode/exec.rs` 为 JS 宿主回调做一次生命周期擦除（附 SAFETY 说明），以及 `crates/oir/src/kernel/turn/tests/hooks_e2e.rs` 在单线程子测试进程中设置环境变量的 SAFETY 块。
- **`scripts/check.sh`**：默认依次跑六个 stage，也可在命令行传 stage 名跑子集：
  1. `fmt` — `cargo fmt --check`（`rustfmt.toml`）；
  2. `clippy` — `cargo clippy -p oir --all-targets -- -D warnings`；
  3. `test` — `cargo test -p oir`，打印 `ok test: N passed`；
  4. `check` — `cargo check --workspace`；
  5. `lines300` — `crates` 下所有 `.rs` 文件（含测试）每个不超过 300 行，打印 `ok lines300: N files, max M lines`；
  6. `boundary` — `crates/oir/src/kernel` 与 `crates/oir/src/tools` 不得出现 `crate::client`，通过打印 `ok boundary`。

每个 stage 输出 `ok <stage>` 或 `FAIL <stage>`；全部通过打印 `gate ok` 并 exit 0，否则打印 `gate FAILED` 并 exit 1。未知 stage 名视为失败。工具链与格式配置见 `rust-toolchain.toml` 与 `rustfmt.toml`。

## 10. 发布

Linux 发布为 musl 静态（x86_64 + aarch64），CI 用 cargo-zigbuild 在 `ubuntu-latest` 上交叉编译；macOS 发布为原生 arm64。三个产物的资产名保持 `oir-linux-x64` / `oir-linux-arm64` / `oir-darwin-arm64`（`site/public/install.sh` 按 `oir-$os-$arch` 拼），build job 对每个产物做大小门禁（基线 +5%）并写入 `$GITHUB_STEP_SUMMARY`，见 `.github/workflows/release.yml`。
