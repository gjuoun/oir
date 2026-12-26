---

title: CLI 参考
description: 全部 flags、输出格式、退出码与交互模式状态。
order: 13
section: config
---

# CLI 参考

`oir` 解析 CLI 参数、加载配置并把每条 headless 命令发给本地 daemon 运行一次 Turn；另有 `oir serve` 子命令开关 daemon；交互模式尚未接线。

## Daemon 模式

每条 `oir -p` / `--prompt-file` 命令都经本地 daemon 执行；daemon 按配置目录隔离（不同配置目录各自一个 daemon），通过本地 Unix domain socket 通信。配置目录解析与 daemon 的 socket/pid/日志文件位置见 [配置目录与 Schema](/zh/docs/config-location/)。`--version` 与 `--help` 仍在本地处理（手写解析器，退出码：帮助/版本 0、用法错误 2）。

- daemon 首次调用自动拉起；后续调用复用同一进程。daemon 不在、上次被强杀留下 stale socket、或二进制升级导致版本不一致时，客户端会清理并重新拉起（版本不一致时自动重试一次）。
- daemon 常驻运行直到显式停止，没有空闲自动退出。用 `oir serve <start|stop|restart|status>` 开关或查询 daemon：`start` 拉起 daemon（已在运行则报告现有进程）并等 ready 后打印 pid/socket；`stop` 让 daemon flush 所有 store 后退出、等 socket 与 pid 文件消失；`restart` 先 stop 再 start；`status` 打印运行状态、pid、socket 路径与版本。`serve` 不需要加载配置，只按配置目录定位 daemon（见 [配置目录与 Schema](/zh/docs/config-location/)）。
- daemon 由首个客户端拉起并继承其环境；请求会携带客户端环境变量供配置解析，但工具与 hook 子进程仍继承 daemon 进程的环境（已知限制）。
- 输出格式、stderr 形状与退出码与进程内运行完全一致。

## Flags

| Flag                           | 说明                                                                                                     |
| ------------------------------ | -------------------------------------------------------------------------------------------------------- |
| `-p, --print <PROMPT>`         | headless 运行一次 Turn 并打印结果。                                                                      |
| `--prompt-file <PATH>`         | 从文件读取 prompt：上限 16 MiB，`-` 读 stdin，空文件报错；与 `-p` 互斥、不接受位置参数，并去掉末尾换行。 |
| `-m, --model <ID>`             | 从已配置 models 中选择模型（优先于 config 的 `model`；未知 id 报错并列出已配置 id）。                    |
| `-s, --session <ID>`           | 恢复指定会话（完整 id 或前缀）；id 不存在报错 `no session <id>`。                                        |
| `-c, --continue`               | 继续当前目录最近的会话，没有则新建。                                                                     |
| `--output-format <FORMAT>`     | `text`（默认）/ `json` / `stream-json`。                                                                 |
| `--file <FILE>`                | 可重复；内联文本附件（单文件上限 1 MiB，拒绝含 NUL 的二进制），需要 `-p` 或 `--prompt-file`。            |
| `--no-save`                    | 使用内存事件库 `:memory:`；不能与 `-c` 或 `-s` 同时使用。                                                |
| `--effort <EFFORT>`            | 推理强度：`low` / `medium` / `high` / `xhigh` / `max`。                                                  |
| `--fast`                       | fast 模式。                                                                                              |
| `-h, --help` / `-v, --version` | 打印帮助 / 版本（`oir 0.0.1`）。                                                                         |

`--db` 已删除（OIR-30）、`--image` 已删除（OIR-68）、权限 flags `--read-only` / `-y` / `--yolo` 已删除（OIR-90，工具调用不再设 gate）：传它们会以参数错误退出（exit 2）；`--no-net`、`--write-root`、`--plugin` 等未实现的 flag 也不存在，会报 `unexpected argument` 并以 exit 2 退出。图片不再经 CLI 附带：让模型用 `media_read` 工具读图片文件（以 image block 发给模型，见 [内建工具](/zh/docs/tools/)）。

`--file` 的每个附件以 `<attached file path="...">...</attached>` 块前置到 prompt，多块之间以换行连接；不做任何展开（commands/skills 已删除，OIR-90）。

## 输出格式

- `text`（默认）：流式打印模型文本，结束时换行；错误打到 stderr（`oir: <msg>`）。
- `json`：运行结束后打印一行 result JSON：`type`、`session_id`、`model`、`model_name`、`stop_reason`、`is_error`、`error`、`result`、`report_path`、`steps`、`usage`（`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`）与 `cost`（`input` / `output` / `cacheRead` / `cacheWrite` / `total`）。
- `stream-json`：每个 Turn 事件一行 JSON（`text_delta` / `tool_call` / `tool_result` / `turn_end`），最后再打印一行 result JSON；警告与错误仍打到 stderr。

## 退出码

| 退出码 | 含义                                                                             |
| ------ | -------------------------------------------------------------------------------- |
| 0      | 成功（包括 `--help` / `--version`）。                                            |
| 2      | 配置 / 参数错误：参数解析失败、flag 冲突、配置加载失败、无 prompt 进入交互模式。 |
| 1      | 运行错误：Turn 失败（非 text 格式仍先打印带 `is_error: true` 的 result JSON）。  |

交互模式尚未接线：不传 `-p` 或 `--prompt-file` 时打印 `oir: interactive mode not wired yet (use -p <prompt>)` 并以退出码 2 结束。

flag 覆盖的配置键见 [配置指南](/zh/docs/configuration/)。
