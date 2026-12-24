---

title: CLI 参考
description: 全部 flags、输出格式、退出码与交互模式状态。
order: 13
section: config
---

# CLI 参考

`oir` 解析 clap flags、加载配置并运行一次 headless Turn；没有子命令，交互模式尚未接线。

## Flags

定义在 `crates/oir/src/client/cli/args.rs`：

| Flag                           | 说明                                                                                                |
| ------------------------------ | --------------------------------------------------------------------------------------------------- |
| `-p, --print <PROMPT>`         | headless 运行一次 Turn 并打印结果。                                                                 |
| `--prompt-file <PATH>`         | 从文件读取 prompt：上限 16 MiB，`-` 读 stdin，空文件报错；与 `-p`、位置参数互斥。                   |
| `-m, --model <ID>`             | 覆盖模型（优先于 config 与 `OIR_MODEL`）。                                                          |
| `-s, --session <ID>`           | 恢复指定会话；id 不存在报错 `no session <id>`。                                                     |
| `-c, --continue`               | 继续当前目录最近的会话，没有则新建。                                                                |
| `--read-only`                  | 只读权限模式：拒绝写、shell 与 MCP；与 `-y` / `--yolo` 互斥。                                       |
| `-y, --yes`                    | auto 权限模式；与 `--read-only` / `--yolo` 互斥。                                                   |
| `--yolo`                       | yolo 权限模式：跳过审批，硬限制与 deny 规则仍生效；与 `--read-only` / `-y` 互斥。                   |
| `--output-format <FORMAT>`     | `text`（默认）/ `json` / `stream-json`。                                                            |
| `--image <FILE>`               | 可重复；只校验文件可读且非空，以 `[image attached: <path>]` 文本占位（图片 content block 未实现）。 |
| `--file <FILE>`                | 可重复；内联文本附件（单文件上限 1 MiB，拒绝含 NUL 的二进制），需要 `-p` 或 `--prompt-file`。       |
| `--no-save`                    | 使用内存事件库 `:memory:`；不能与 `-c` 或 `-s` 同时使用。                                           |
| `--effort <EFFORT>`            | 推理强度：`low` / `medium` / `high` / `xhigh` / `max`。                                             |
| `--fast`                       | fast 模式。                                                                                         |
| `-h, --help` / `-v, --version` | clap 自动生成帮助与版本（`oir 0.0.1`）。                                                            |

`--db` 已删除（OIR-30）：传它会以参数错误退出；`--no-net`、`--write-root`、`--plugin` 等未实现的 flag 也不存在，clap 报 unexpected argument。

`--file` 的每个附件以 `<attached file path="...">...</attached>` 块前置到 prompt，`--image` 占位排在其后；附件前缀不参与 command / skill 展开。

## 输出格式

- `text`（默认）：流式打印模型文本，结束时换行；错误打到 stderr（`oir: <msg>`）。
- `json`：运行结束后打印一行 result JSON：`type`、`session_id`、`model`、`stop_reason`、`is_error`、`error`、`result`、`steps`、`usage`。
- `stream-json`：每个 Turn 事件一行 JSON（`text_delta` / `tool_call` / `tool_result` / `turn_end`），最后再打印一行 result JSON（`crates/oir/src/client/cli/events.rs`）。

## 退出码

| 退出码 | 含义                                                                              |
| ------ | --------------------------------------------------------------------------------- |
| 0      | 成功（包括 `--help` / `--version` 与 `-p "/skills"`）。                           |
| 2      | 配置 / 参数错误：clap 解析失败、flag 冲突、配置加载失败、无 prompt 进入交互模式。 |
| 1      | 运行错误：Turn 失败（非 text 格式仍先打印带 `is_error: true` 的 result JSON）。   |

交互模式尚未接线：不传 `-p` 或 `--prompt-file` 时打印 `oir: interactive mode not wired yet (use -p <prompt>)` 并以退出码 2 结束。

flag 覆盖的配置键见 [配置指南](/docs/configuration/)，权限模式细节见 [权限](/docs/permissions/)。
