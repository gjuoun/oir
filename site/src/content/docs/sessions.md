---

title: 会话与事件存储
description: SQLite 事件溯源存储、追加与分支、session 子命令、steer/queue/stop 与压缩阈值。
order: 3
section: runtime
---

# 会话与事件存储

oir 把每个会话保存为 SQLite 里的一棵不可变事件树：Turn、工具结果与压缩摘要都追加为事件，分支只移动 head，从不删除事件。

## 数据库与表

- 数据库文件是配置目录下的 `oir.db`（位置与回退见 [配置目录与 Schema](/zh/docs/config-location/)）。
- 数据库包含 `sessions`、`events`、`mcp_catalog`、`blobs` 与 `projects` 等表。
- 数据库按 `PRAGMA user_version` 执行 v1–v5 迁移：v1 给 sessions 增加 parent_session / spawn_event / agent 与索引，v2 建 `blobs`，v3 建 `projects`，v4 给 mcp_catalog 增加 expires_ns / cache_scope / auth_hash，v5 建 `idx_sessions_cwd_created` 索引供按 cwd 查最新会话。

## 追加、head 与路径

- 追加事件先在内存排队并立即推进内存 head（`parent_id` 指向当前 head）；后台 flusher 在一个 `IMMEDIATE` 事务里批量插入事件并更新 `sessions.head`，读合并未刷盘事件（read-your-writes），Turn 结束时强制 flush。
- 事件路径用递归 CTE 从叶到根取得；当前 head 的路径也按同样方式读取。
- `assistant` 事件 payload 含内容块、`stop_reason` 与 usage（仅写 `input_tokens` / `output_tokens`，不含 `cache_read_tokens` / `cache_write_tokens`）；只有产生文本或思考 delta 的步骤才会记录自埋点的 `ttft_ms`（请求发出→首个 content/thinking delta）与 `decode_ms`（首个 delta→流结束，毫秒），纯工具调用步骤与旧数据不含这两个字段。
- 移动 head 接受完整 id、前缀或后缀（真实事件 id 为 `e_` + 24 位十六进制共 26 字符），非空参数均要求 ≥4 字符（先判长度再查库），传空串 `""` 会把 `sessions.head` 清为 `NULL`；只移动 head，从不删除事件，因此支持 rewind 与分支。

## 会话与 Blob

- 会话记录支持创建、读取、列出根会话（只列根会话，按 `created_ns` 新到旧）与设置标题。新会话（root 与子 agent 共用同一生成器）id 为 `s_` + 6 个 base36 随机字符（共 8 字符），生成时查库查重、冲突重摇；id 不再时间有序，排序看 `created_ns`。导入会话可保留指定的 `opts.id`。子 agent 会话通过父会话、spawn 事件与 agent 字段关联父 Turn；fork 子会话可以把初始 head 指向父事件。
- 内容 blob 以 SHA-256（小写十六进制）为 key 去重，并可按 hash 取回。

## 会话选择与控制

| 命令                                   | 行为                                                                                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `oir session new [PROMPT]`             | 新建会话（可用 `--session <id>` 指定 id）；带 PROMPT 运行第一轮，不带则打印 id。                                                                                                                                                                                                                                                                                                                                          |
| `oir session continue [<id>] [PROMPT]` | 恢复指定会话（完整 id 或前缀）；省略 id 时恢复当前目录最新会话（无会话则自动新建）；只传一个位置参数且匹配不到会话（或为 `-`）时把它当 prompt（`-` 读 stdin）；不带 PROMPT 打印解析后的 id。                                                                                                                                                                                                                              |
| `oir session list`                     | 每行一个会话（最多返回 1,000 条）：id、`running` / `idle`、created/updated、标题（或 cwd）。                                                                                                                                                                                                                                                                                                                              |
| `oir session show <id>`                | key: value 块：id、title、cwd、created/updated、events、状态、最后 stop_reason、model、usage 汇总、cost、stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。注：因落库只存 `input_tokens`/`output_tokens`（且跳过 `compaction` 事件），`cache_read` 与 `cache_write` 恒为 `0`，cost 也不含缓存 token；完整缓存 usage 与 cost 见 `json`/`stream-json` result。 |
| `oir session steer <id> <text...>`     | 在运行中 turn 的下一个 step 边界注入 user 消息；会话空闲时行为同 `queue`。                                                                                                                                                                                                                                                                                                                                                |
| `oir session queue <id> <text...>`     | 当前 turn 结束后投递并开始新一轮 turn。                                                                                                                                                                                                                                                                                                                                                                                   |
| `oir session stop <id>`                | 取消运行中的 turn 并清空待投递的 `steer` / `queue`（`stop` 命令本身打印 `stopped <id>` 并退出 0，空闲则退出 1）；被取消的运行进程以 `stop_reason: cancelled` 与退出码 130 结束，会话仍可继续。                                                                                                                                                                                                                            |

对已有运行中 turn 的会话再发 Run 会返回错误。turn 结束后若队列非空，daemon 在同一连接上继续下一轮 turn；steer 以 `steer` 事件落库，并在重建消息时作为 user 消息。

## 压缩阈值

- 压缩阈值由模型的 `contextWindow` 与生效输出上限（`max_tokens` 非 0 时取它，否则取模型 `maxTokens`）推导（OIR-79 起不再是配置键，已删键见 [配置](/zh/docs/configuration/)）：先为输出预留该上限（若上限 ≥ 窗口则退回整个窗口作为预算），窗口 < 512k（十进制 `512_000`）时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口为 0 时不压缩（配置里的 `contextWindow` 必须为正整数）。
- 样例：128,000 窗口 / 16,384 输出 → 83,712；200,000 / 16,384 → 137,712；1,048,576（1 MiB）/ 384,000 → 332,288（十进制 1,000,000 / 384,000 → 308,000）。
- 压缩结果写成 `compaction` 事件（含摘要、保留起点与模式等）；后续重建消息时，把摘要与保留起点之后的可见历史合并。

压缩的两种模式见 [工作原理](/zh/docs/architecture/)，配置键见 [配置](/zh/docs/configuration/)。
