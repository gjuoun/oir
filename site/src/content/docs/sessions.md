---

title: 会话与事件存储
description: SQLite 事件溯源存储、追加与分支、-s/--session、-c/--continue、--no-save 与压缩阈值。
order: 3
section: runtime
---

# 会话与事件存储

oir 把每个会话保存为 SQLite 里的一棵不可变事件树：Turn、工具结果与压缩摘要都追加为事件，分支只移动 head，从不删除事件。

## 数据库与表

- 数据库文件是配置目录下的 `oir.db`（位置与回退见 [配置目录与 Schema](/zh/docs/config-location/)）；`--no-save` 使用内存库 `:memory:`，不落盘。
- 数据库包含 `sessions`、`events`、`mcp_catalog`、`blobs` 与 `projects` 等表。
- 数据库按 `PRAGMA user_version` 执行 v1–v4 迁移：v1 给 sessions 增加 parent_session / spawn_event / agent 与索引，v2 建 `blobs`，v3 建 `projects`，v4 给 mcp_catalog 增加 expires_ns / cache_scope / auth_hash。

## 追加、head 与路径

- 追加事件先在内存排队并立即推进内存 head（`parent_id` 指向当前 head）；后台 flusher 在一个 `IMMEDIATE` 事务里批量插入事件并更新 `sessions.head`，读合并未刷盘事件（read-your-writes），Turn 结束时强制 flush。
- 事件路径用递归 CTE 从叶到根取得；当前 head 的路径也按同样方式读取。
- 移动 head 接受完整 id、前缀或 ≥4 字符后缀，只移动 head，从不删除事件，因此支持 rewind 与分支。

## 会话与 Blob

- 会话记录支持创建、读取、列出根会话（只列根会话）与设置标题。子 agent 会话通过父会话、spawn 事件与 agent 字段关联父 Turn；fork 子会话可以把初始 head 指向父事件。
- 内容 blob 以 SHA-256（小写十六进制）为 key 去重，并可按 hash 取回。

## 会话选择

| Flag                 | 行为                                                              |
| -------------------- | ----------------------------------------------------------------- |
| `-s, --session <id>` | 恢复指定会话（完整 id 或前缀）；id 不存在时报 `no session <id>`。 |
| `-c, --continue`     | 继续当前目录最新的会话（按 `created_ns`），没有则新建。           |
| （不传）             | 新建会话。                                                        |

`--no-save` 不能与 `-c/--continue` 或 `-s/--session` 同时使用；这两个组合会直接报错（exit 2）。

## 压缩阈值

- 压缩阈值由模型的 `contextWindow` 与 `maxTokens` 推导（OIR-79 起不再是配置键，已删键见 [配置](/zh/docs/configuration/)）：先为输出预留 `maxTokens`，窗口 < 512k 时取剩余的 75%、≥ 512k 时取 50%，下限 min(64k, 预算 × 85%)，上限预算 × 85%；窗口为 0 时不压缩（配置里的 `contextWindow` 必须为正整数）。
- 样例：128k 窗口 / 16,384 输出 → 83,712；200k / 16,384 → 137,712；1M / 384k → 332,288。
- 压缩结果写成 `compaction` 事件（含摘要、保留起点与模式等）；后续重建消息时，把摘要与保留起点之后的可见历史合并。

压缩的两种模式见 [工作原理](/zh/docs/architecture/)，配置键见 [配置](/zh/docs/configuration/)。
