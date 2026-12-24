---

title: 会话与事件存储
description: SQLite 事件溯源 store、append/head/path、set_head、-s/--session、-c/--continue、--no-save 与压缩阈值。
order: 3
section: runtime
---

<!-- sources: docs/architecture.md crates/oir/src/kernel/store/schema.rs crates/oir/src/kernel/store/open.rs crates/oir/src/kernel/store/events.rs crates/oir/src/kernel/store/sessions.rs crates/oir/src/kernel/store/blobs.rs crates/oir/src/client/cli/args.rs crates/oir/src/kernel/config/types.rs crates/oir/src/kernel/context/tokens.rs docs/features/areas/session.ts docs/features/areas/flags.ts -->

# 会话与事件存储

oir 把每个会话保存为 SQLite 里的一棵不可变事件树：Turn、工具结果与压缩摘要都追加为事件，分支只移动 head，从不删除事件。

## 数据库与表

- 数据库文件是配置目录下的 `<config dir>/oir.db`；`--no-save` 使用内存库 `:memory:`，不落盘。
- `crates/oir/src/kernel/store/schema.rs` 建表 `sessions`、`events`、`mcp_catalog`。
- `crates/oir/src/kernel/store/open.rs` 按 `PRAGMA user_version` 执行 v1–v4 迁移：v1 给 sessions 增加 parent_session/spawn_event/agent 与索引，v2 建 `blobs`，v3 建 `projects`，v4 给 mcp_catalog 增加 expires_ns/cache_scope/auth_hash。

## append、head 与 path

- `crates/oir/src/kernel/store/events.rs` 的 `append` 在 IMMEDIATE 事务中插入新事件（`parent_id` 指向当前 head），并原子更新 `sessions.head`。
- `path` 用递归 CTE 从叶到根取事件路径，`head_path` 取当前 head 的路径。
- `set_head` 只移动 head（接受完整 id、前缀或 ≥4 字符后缀），从不删除事件，因此支持 rewind 与分支。

## 会话与 Blob

- `crates/oir/src/kernel/store/sessions.rs` 提供 `create_session`、`get_session`、`list_sessions`（只列根会话）与 `set_title`。子 agent 会话通过 `parent_session` / `spawn_event` / `agent` 关联父 Turn；fork 子会话可以把初始 head 指向父事件。
- `crates/oir/src/kernel/store/blobs.rs` 的 `put_blob` 以内容 SHA-256（小写十六进制）为 key 去重，`get_blob` 按 hash 取回。

## 会话选择

| Flag                 | 行为                                                    |
| -------------------- | ------------------------------------------------------- |
| `-s, --session <id>` | 恢复指定会话；id 不存在时报 `no session <id>`。         |
| `-c, --continue`     | 继续当前目录最新的会话（按 `created_ns`），没有则新建。 |
| （不传）             | 新建会话。                                              |

`--no-save` 不能与 `-c/--continue` 或 `-s/--session` 同时使用；这两个组合在 `crates/oir/src/client/cli/args.rs` 的 `validate_cli_conflicts` 中直接报错（exit 2）。

## 压缩阈值

- `compact_threshold` 控制触发上下文压缩的 token 阈值，默认 400,000（`crates/oir/src/kernel/context/tokens.rs` 的 `DEFAULT_COMPACT_THRESHOLD_TOKENS`）。
- 压缩结果写成 `compaction` 事件（含 summary、`keep_from`、mode 等）；后续重建消息时 `replay_messages` 渲染摘要并与 `keep_from` 之后的可见切片合并。

压缩的 Cached / Condensed 两种模式见 [架构概览](/docs/architecture/)，配置键见 [配置](/docs/configuration/)。
