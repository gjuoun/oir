---

title: 架构概览
description: 三层模块、Turn 状态机、codemode 与上下文压缩、权限与门禁的概览。
order: 2
section: runtime
---

# 架构

本文压缩自仓库根的 `docs/architecture.md`，描述 `crates/oir/src` 的当前代码结构。

## 三层与依赖方向

| 层     | 路径                    | 职责                                                                                         |
| ------ | ----------------------- | -------------------------------------------------------------------------------------------- |
| client | `crates/oir/src/client` | CLI 参数解析、加载配置与 skills/commands、驱动 headless Turn 并渲染输出。                    |
| kernel | `crates/oir/src/kernel` | Turn 状态机、配置、事件存储、模型调用、工具分发、权限 gate、hooks、MCP、codemode、子 agent。 |
| tools  | `crates/oir/src/tools`  | 内建工具实现与注册表：read/write/edit/bash、后台 process、输出截断。                         |

依赖方向为 `client` → `kernel` → `tools`。`crates/oir/src/kernel` 与 `crates/oir/src/tools` 不得引用 `crate::client`，由 `scripts/check.sh` 的 boundary stage 强制检查；三层通过 `ToolCtx`、`ToolOutput`、`ToolClass` 等纯数据类型交互。

## kernel 模块

| 模块      | 路径                               | 职责                                                                               |
| --------- | ---------------------------------- | ---------------------------------------------------------------------------------- |
| agent     | `crates/oir/src/kernel/agent`      | 从 head path 重建 canonical 消息、system prompt 与 tool defs。                     |
| catalog   | `crates/oir/src/kernel/catalog.rs` | 模型 id → `ModelSpec`（`WireApi`、`base_url`、`secret_name`）。                    |
| codemode  | `crates/oir/src/kernel/codemode`   | rquickjs 沙箱；每次新建 Runtime/Context，默认 64 MiB 堆、60 s 墙钟。               |
| context   | `crates/oir/src/kernel/context`    | token 估算与压缩决策（visible / minimal_cut / choose_cut / keep_budget）。         |
| dispatch  | `crates/oir/src/kernel/dispatch`   | 工具分发：解析 → before_tool hooks → gate → execute → after_tool hooks。           |
| gate      | `crates/oir/src/kernel/gate`       | 唯一权限决策点；硬限制 → 规则 deny > ask > allow → 权限模式。                      |
| hooks     | `crates/oir/src/kernel/hooks`      | 六个生命周期事件与 plugin/shell hook 答案合并。                                    |
| llm       | `crates/oir/src/kernel/llm`        | 模型流式请求 supervisor；`RetryPolicy` 最多 8 次，仅在无输出 delta 前重试。        |
| mcp       | `crates/oir/src/kernel/mcp`        | MCP 客户端：stdio/HTTP transport、启动时 catalog 快照、tools/resources/prompts。   |
| rules     | `crates/oir/src/kernel/rules`      | allow/ask/deny 规则解析与匹配（shell 复合命令逐段、路径 glob、web_fetch domain）。 |
| scope     | `crates/oir/src/kernel/scope.rs`   | `CancellationToken` 包装；父取消传播到所有子任务。                                 |
| secrets   | `crates/oir/src/kernel/secrets.rs` | 凭据查找：macOS keychain（service `oi`）→ 0600 `secrets.json` 回退。               |
| skills    | `crates/oir/src/kernel/skills`     | `SKILL.md` 注册表与 slash 展开。                                                   |
| store     | `crates/oir/src/kernel/store`      | SQLite 事件溯源树：append、path、head_path、set_head、blob。                       |
| subagent  | `crates/oir/src/kernel/subagent`   | 子 agent profile 与 spawn 准备（fresh/fork、worktree、background）。               |
| transport | `crates/oir/src/kernel/transport`  | reqwest 流式 POST 与增量 SSE 解析。                                                |
| turn      | `crates/oir/src/kernel/turn`       | Turn 状态机入口 `run_turn` 与各子步骤。                                            |
| wire      | `crates/oir/src/kernel/wire`       | 四家 wire adapter：anthropic、completions、responses、gemini。                     |

## Turn 状态机

每个 Turn 从 `crates/oir/src/kernel/turn/entry.rs` 进入 `loop_impl`，在当前线程串行推进，工具调用按模型给出的顺序逐个执行：

1. **写入用户事件**：传入 prompt 时在 head 追加 `user` 事件；fork 子 agent 可复用已种子化的历史。
2. **pre-hooks**：首次进入触发 `session_start`；每次带 prompt 触发 `user_prompt`，`block` 会把 head 退回并结束 Turn；`context` 作为 context 事件注入。
3. **step 循环**（默认上限 `max_steps = 200`）：
   - drain 后台工作：按 `max_parallel` 运行排队中的后台子 agent，回收完成的后台 shell job。
   - step 内压缩与模型流：估算 token，达到 `compact_threshold` 时先 Cached 压缩；若请求 overflow 则用 Condensed 压缩重试，最多 2 次。
   - 把结果写成 `assistant` 事件并记录 usage。
   - `max_tokens` 截断时未完成的 tool_use 写成“未执行”错误结果，连续 3 次截断即以 `max_tokens` 结束，否则注入续写提示进入下一步。
   - 无 tool_calls 时运行 stop hooks（连续上限 8）；没有 `continue` 则 drain 后台、发出 `TurnEnd` 并结束。
   - 有 tool_calls 时逐个执行并写入 `tool_result`：`agent` 递归运行子 agent；`codemode` 外层过 Meta gate 后脚本内每次调用单独过 gate；MCP 工具走 `mcp__<server>__<tool>`；其余走 `dispatch/tool_use.rs`。
4. **max_steps 用尽**：drain 后台工作、触发 `turn_end` 通知，并以 `max_steps` 结束。

取消统一使用 `CancellationToken`；step 开始、模型流等待/读取与工具执行前都会检查。

## 持久层：store

`crates/oir/src/kernel/store` 用 SQLite 保存事件溯源会话树（数据库为 `<config dir>/oir.db`，`--no-save` 使用 `:memory:`）：`append` 原子移动 head、`set_head` 只移 head 不删事件、blob 按 SHA-256 去重。详见 [会话与事件存储](/docs/sessions/)。

## 模型层

`crates/oir/src/kernel/catalog.rs` 按模型 id 选择四家 wire API 之一，`crates/oir/src/kernel/secrets.rs` 查找凭据（macOS keychain → 0600 `secrets.json`），`crates/oir/src/kernel/llm` 负责流式请求与重试。详见 [模型与 Provider](/docs/models/)。

## codemode 与 compact

- **codemode**：rquickjs 每次调用新建 Runtime/Context，JS prelude 暴露 `console`、`text(v)`、`ALL_TOOLS` 与 `tools` 代理；默认堆 64 MiB、墙钟 60 s；外层过 Meta gate，内层每次调用再过 gate。
- **compact**：阈值默认 400,000 tokens（`compact_threshold` 可覆盖），以最近一次 assistant usage 为锚点估算。Cached 模式复用 system/tools/历史并追加压缩指令（摘要预算 32,000 tokens）；Condensed 模式在 overflow 时构造裁剪后的纯文本 transcript。摘要写成 `compaction` 事件，`replay_messages` 渲染 `<conversation-summary>` 与可见切片合并；保留预算取 `KEEP_TOKENS`（20,000）、阈值/8、估算/4 的最小值。

## 权限 gate、规则与 hooks

- **gate**：先应用硬限制（read-only 拒绝写/shell/MCP；受保护敏感目录拒绝；规范化路径阻止逃逸），再按 deny > ask > allow 规则覆盖权限模式。write 默认受 `write_roots`（默认 cwd）约束；Ask 模式读自动允许，写/shell/MCP 需询问；Yolo 全放行但硬限制与 deny 仍生效。headless 没有 prompter/reviewer，Ask 与 Review 返回错误 tool_result。
- **rules**：规则写作 `tool` 或 `tool(spec)`，shell 复合命令拆段检查且命令替换/重定向不放行 allow；路径用 globset 匹配；web_fetch 支持 `domain:host`。
- **hooks**：六个事件（session_start / user_prompt / before_tool / after_tool / stop / notification）接收 stdin JSON 与环境变量上下文；exit 0 成功、exit 2 阻断/继续；答案可含 context、block/deny、input、content、append、continue。

## Lints 与门禁

- 根 `Cargo.toml` 的 workspace lints：`unsafe_code = "deny"`；clippy 对 `unwrap_used`、`expect_used`、`panic`、`todo`、`unimplemented`、`dbg_macro` 等设为 deny，`pedantic` 为 warn；测试构建放开部分 lint。
- `scripts/check.sh` 依次跑 fmt / clippy / test / check / features / lines300 / boundary，每个 stage 打印 `ok` 或 `FAIL`，全部通过打印 `gate ok`。
