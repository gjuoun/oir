---

title: Host 模式
description: 让外部 coding harness 经 ACP 当主 Agent、跑在 oir 进程与界面里，并通过 MCP 使用 oir 的委派工具。
order: 7
section: capabilities
---

# Host 模式

Host 模式把主控权反转过来：外部 coding harness（经 ACP stdio 协议接入）担任主 Agent，但运行在 `oir` 的进程与界面里；`oir` 充当 ACP client 与宿主。harness 保留自己的原生工具（文件读写、shell 等；是否跳过审批由模板 `command` 的参数按该 harness 的方式决定），而 `oir` 的 subagent 与 peer 委派工具通过 MCP 暴露给它。

## 用法与模板

通过 `--host <TEMPLATE>` 启用 Host 模式。**必须与 `-p` / `--print` 一起使用**，否则报错退出码 2；`--host` 缺值或传空串同样报错退出码 2。

`TEMPLATE` 是一个 `type: acp` 的 peer 模板名，放在全局配置目录的 `peers/` 下（默认 `~/.config/oir/peers/<模板名>.md`；项目层 `<cwd>/.oir/peers/*.md` 仍只允许 `type: oir`）。模板不存在时报错 ``host template `<name>` not found``；kind 不是 `acp` 时报错 ``host template `<name>` must be type acp``。Host 会话的 `model` / `effort` / `mode` 来自模板（与 Peer 一致），不取 CLI 的 `-m` / `--effort`。

示例模板（`~/.config/oir/peers/harness.md`；`command` 换成你的 ACP harness 启动命令）：

```markdown
---

type: acp
command: ["your-acp-harness", "acp"]
description: 外部 ACP harness（host）
---
```

模板字段与严格解析规则见 [Peer 模板](/zh/docs/peer-templates/)；若同一个 `type: acp` 模板用于 [Peer 同事](/zh/docs/peers/) 则作为后台同事被调用。

启动与续跑命令：

```bash
# 新建 Host 会话（print mode，必须带 -p）
oir -p --host harness "检查仓库构建脚本并给出修改建议"

# 续跑当前目录最近的 Host 会话（必须匹配同一模板）
oir -p --host harness --continue "继续完成刚才的修改"

# 指定会话 id 续跑（或用该 id 新建 Host 会话）
oir -p --host harness --session my-host "补充单元测试"
```

## 首次运行流程

每次新开 Host 会话时，`oir` 按以下顺序驱动外部 harness：

1. 启动 harness 子进程（继承 daemon 环境并叠加模板 `env`，在会话 `cwd` 下执行模板 `command`）。
2. 发送 ACP `initialize` 握手。
3. 发送 `session/new`，注册 `oir` 的 MCP shim：
   `mcpServers: [{ name: "oir", command: <oir 可执行文件>, args: ["mcp-serve"], env: { OIR_DAEMON_SOCKET, OIR_HOST_TOKEN, OIR_HOST_SESSION } }]`。
   例外：kiro（v3）会丢弃 ACP 直传的 stdio `mcpServers` 条目（其 `mcpCapabilities` 只有 http/sse），改为在会话开始前把同一份 shim 条目合并写入 workspace 配置 `<cwd>/.kiro/settings/mcp.json` 的 `mcpServers.oir`，`session/new`（及续跑的 `session/load`）传 `mcpServers: []`；运行结束时原文件字节会被恢复（原本不存在则删除新建文件）。同一 daemon 内同一 cwd 同时只能跑一个 kiro host 会话（第二个直接报错；不同 daemon 之间不互斥）。已有 `mcp.json` 不是合法 JSON 或 `mcpServers` 不是对象时拒绝覆盖；新建目录 0700、写入期间文件 0600（同目录临时文件原子替换），`.kiro` / `.kiro/settings` / `mcp.json` 为 symlink 或 `mcp.json` 不是普通文件/超过 1 MiB 时报错。模板 `command` 带 `--workspace-trust untrusted` 时 kiro 不会加载 workspace 配置，`oir` 会明确报错而不是静默无工具。
4. 按模板与 harness 暴露的配置项应用 `model` / `effort` / `mode`。
5. 首轮发送 `host system prompt` + 空行 + 用户 prompt；后续每轮只发送任务文本（不发 role prompt；Host 模式使用 `host system prompt`）。

## host system prompt 与 `<oir-mcp>`

ACP 协议没有独立的 system prompt 字段，因此 `oir` 只在新会话首轮把 `host system prompt` 作为首条 prompt 的前缀注入，顺序与主 agent 的 root 会话对齐：

1. host 版 base preamble（说明运行在工作区并由 host harness 使用原生工具）
2. host 版 `<rules>`（同 turn 并行发射独立工具调用、先窄测再统一跑一次 gate、委派始终异步且不轮询、简洁回复、列出读写过的文件路径）
3. `<oir-mcp>`
4. `append_system_prompt`（配置非空时追加）
5. `<project_context>`
6. `<cwd>`

Host 模式**不渲染 `<codemode>` 段**：没有 `codemode` 工具，也没有 `tools.<name>()` 代理。

`<oir-mcp>` 段列出六个 MCP 委派工具，注入当前可用的 `presets` 与 `peers` 列表，并按模板 `command` 的程序名渲染调用形态（默认 `call_mcp_tool`）：

| harness 形态 | 调用形式                                                                      |
| ------------ | ----------------------------------------------------------------------------- |
| 默认形态     | `call_mcp_tool { ServerName: "oir", ToolName: "<tool>", Arguments: { ... } }` |
| Claude Code  | `mcp__oir__<tool>`（输入参数对象直接作为工具入参）                            |
| kiro         | `tool::oir::<tool>`（deferred：先用内置 `load_resource` 以 `id` 参数（`tool::oir::<tool>`）加载 schema，再以参数对象调用） |

## MCP shim 与六个委派工具

`oir mcp-serve` 是供 harness 拉起的隐藏 stdio MCP server 子命令（不直接面向用户调用），支持以下 JSON-RPC 方法：

- `initialize`：返回协议版本、`tools` 能力与 `serverInfo`（`oir`）。
- `server/discover` / `ping`：返回 `{}`（兼容部分 harness 的非标准探测请求）。
- `tools/list`：经 daemon socket 发送 `HostTools` 请求，返回六个委派工具的定义。
- `tools/call`：经 daemon socket 发送 `HostToolCall` 请求，由与 `(session_id, cwd)` 绑定的 `OIR_HOST_TOKEN` 鉴权，把结果作为 MCP tool result 返回给 harness。

六个工具与主 agent 模式语义相同（后台运行、立即返回带 `job_id` 的 ack、报告稍后到达）：

| 工具           | 说明                                                                                                              |
| -------------- | ----------------------------------------------------------------------------------------------------------------- |
| `agent_prompt` | 启动或续跑后台 subagent job（preset / `fresh` 或 `fork`）；由独立于 Turn 循环的 `HostAgentService` 在工作线程运行 |
| `agent_steer`  | 给运行中或排队中的 subagent job 追加指令                                                                          |
| `agent_kill`   | 取消 subagent job 的当前 turn（会话保留，空闲时幂等）                                                             |
| `peer_prompt`  | 启动或续跑后台 peer job（支持 `type: acp` 与 `type: oir` 模板）                                                   |
| `peer_steer`   | 给运行中的 peer job 追加指令（`type: oir` 原生注入；`type: acp` 以同一 session 的第二条 `session/prompt` 送达）   |
| `peer_kill`    | 取消 peer job 的当前 turn（会话保留，空闲时幂等）                                                                 |

详细参数与模板规则见 [子 Agent](/zh/docs/subagents/) 与 [Peer 同事](/zh/docs/peers/)。

## 报告回注与流式输出

每轮 `session/prompt` 结算后，daemon 会检查本会话新产生的后台报告与排队消息：

- **peer 报告**（`peer_report`）：渲染为 `<peer-result job-id="…">` 包裹的 JSON（含 `status`、`report`、`transcript_path`、`usage`）。
- **subagent 报告**（`agent_report`）：渲染为 `[subagent job <preset> · <status> · job_id <id>]`（存在报告文件时附带 `report: <path>` 行）加报告正文。
- **排队文本**：经 `oir session queue` / `steer` 排队的文本也会作为下一轮 prompt 投递；空闲 Host 会话被它们唤醒时同样按 `host:<模板名>` 标签回到 Host 循环（而不是普通 turn 循环）。

本轮新增的报告会被合并成下一条 prompt 发给 harness。若队列为空但本会话仍有 running 的 peer 或 subagent job，host 循环会等待它们完成（最长 **30 分钟**）后再回注。

流式输出方面，ACP 的 `session/update` 通知会翻译成 `oir` 的协议 `Line`（与主 agent 共用同一套渲染器）：

- `agent_message_chunk` → `TextDelta`（汇总为本轮 `Result` 的 `result` 文本）
- `tool_call` → `ToolCall`
- `tool_call_update` → 进行中为 `InnerToolCall`，`completed` / `failed` 为 `ToolResult`
- `agent_thought_chunk` → 从流中丢弃（保留在 transcript）
- `usage_update` → 累计到本轮 usage
- 每轮结束发出 `Result` 行（`stop_reason` 来自 harness，取消时为 `cancelled`）

由于 ACP 通知帧不带 turn id，同一 Host 会话按单飞排队执行。

## 会话、store 与续跑

- Host 会话是普通 root oir session，数据库 `sessions.agent` 列为 `host:<模板名>`，`oir session list` 可见（状态为 `idle` / `running`，与普通会话一致）。
- 启动新 harness 会话时，会在 store 里写入 `host_session` 事件记录模板名与 `harness_session_id`。
- 每轮结束追加 `user`、`assistant`（含 text 与 `tool_use` blocks、usage、`stop_reason`、`model`）以及每个已完成工具调用的 `tool_result` 事件。
- transcript 保存在 `<temp_dir>/oir/peer-<session_id>-transcript.jsonl`（私有文件，与 Peer 一致）；harness stderr 保存在同目录的 `peer-<session_id>-stderr.log`（私有 `0600`，请求失败时只回显本次 spawn 追加的尾部）。
- 使用 `--continue` / `-c` 或 `--session <id>` 命中已有 Host 会话时，要求与该会话记录的是同一个模板（否则报错，提示用 `--host <name>` 开新会话）；`--host` 指向已存在的非 Host 会话也会报错。
- 续跑时走 ACP `session/load`（带上同一份 `mcpServers`；kiro 例外：传 `mcpServers: []`，沿用 workspace 的 `mcp.json`），直接延续 harness 侧的历史上下文，不再重发 `host system prompt`；如果 harness 拒绝 `session/load`，`oir` 会报错并提示改开新会话。

## 取消

通过 `oir session stop <id>`（或取消信号 / Ctrl-C）终止正在运行的轮次时，`oir` 会向 harness 发送 ACP `session/cancel`，宽限 **10 秒**后强杀子进程；本轮以 `stop_reason: cancelled` 结束，退出码为 **130**（与普通 turn 一致）。在 `-p` 模式下，客户端断开连接也会中止 daemon 中对应的 Host 任务并结束子进程。

## 限制与范围外

- 仅支持全局层 `type: acp` 模板（项目层只允许 `type: oir`）；必须搭配 `-p` / `--print` 使用（暂不提供交互式 Host REPL）。
- 单会话单飞排队（ACP 帧不带 turn id）。
- 不通过 MCP 暴露 `shell` / `process` 工具（文件与 shell 操作走 harness 原生工具）。
- 范围外：远程 host、跨 daemon、attach 已有 session、`oir acp` server（见 [路线图](/zh/docs/roadmap/)）、其它 harness 的真机验证（agy 已做过真机验证；kiro v3 的握手、配置项、workspace stdio MCP 与 `load_resource` 已实测，完整委派调用审批闭环因限流待补测；Claude Code 只渲染了调用形态）。
- daemon 被强杀或崩溃时不会执行恢复逻辑，`<cwd>/.kiro/settings/mcp.json` 可能残留已失效的 `oir` 条目（daemon 重启后旧 token 不可用），需手动清理。

相关页面：[Peer 同事](/zh/docs/peers/)、[Peer 模板](/zh/docs/peer-templates/)、[子 Agent](/zh/docs/subagents/)、[CLI 参考](/zh/docs/cli/)。
