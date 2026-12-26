---

title: CLI 参考
description: 全部 flags、子命令、输出格式与退出码。
order: 13
section: config
---

# CLI 参考

`oir` 解析 CLI 参数、加载配置并把每条 prompt 运行发给本地 daemon；`oir session ...` 管理并控制会话，`oir serve` 开关 daemon；交互模式尚未接线。

## 用法

```
oir [OPTIONS] [PROMPT]
oir session new [PROMPT]
oir session continue [<ID>] [PROMPT]
oir session list
oir session show <ID>
oir session steer <ID> <TEXT...>
oir session queue <ID> <TEXT...>
oir session stop <ID>
oir serve <start|stop|restart|status>
```

PROMPT 是位置参数；`-` 读 stdin。

## Daemon 模式

每条 prompt 运行都经本地 daemon 执行；daemon 按配置目录隔离（不同配置目录各自一个 daemon），通过本地 Unix domain socket 通信（Windows 为命名管道，协议相同）。配置目录解析与 daemon 的 socket/pid/日志文件位置见 [配置目录与 Schema](/zh/docs/config-location/)。`--version` 与 `--help` 仍在本地处理（手写解析器，退出码：帮助/版本 0、用法错误 2）。

- daemon 首次调用自动拉起；后续调用复用同一进程。并发首调经配置目录下的 `daemon.lock` 串行化启动，只会有一个 daemon 绑定 socket，其余进程复用已就绪的 daemon。daemon 不在、上次被强杀留下 stale socket、或二进制升级导致版本不一致时，客户端会清理并重新拉起（版本不一致时自动重试一次）。
- daemon 常驻运行直到显式停止，没有空闲自动退出。用 `oir serve <start|stop|restart|status>` 开关或查询 daemon：`start` 拉起 daemon（已在运行则报告现有进程）并等 ready 后打印 pid/socket；`stop` 让 daemon flush 所有 store 后退出、等 socket 与 pid 文件消失；`restart` 先 stop 再 start；`status` 打印运行状态、pid、socket 路径与版本。`serve` 不需要加载配置，只按配置目录定位 daemon（见 [配置目录与 Schema](/zh/docs/config-location/)）。
- daemon 由首个客户端拉起并继承其环境；请求会携带客户端环境变量供配置解析，但工具与 hook 子进程仍继承 daemon 进程的环境（已知限制）。
- 输出格式、stderr 形状与退出码与进程内运行完全一致。

## Session 子命令

- `oir session new [PROMPT]`：新建会话；带 PROMPT 时运行第一轮，不带时只创建并打印 session id。
- `oir session continue [<ID>] [PROMPT]`：恢复给定会话；省略 id 时恢复当前目录最近的会话；不带 PROMPT 时打印解析后的 id。
- `oir session list`：每行一个会话：id、状态（`running` / `idle`）、created/updated 时间与标题（无标题时显示 cwd）。
- `oir session show <ID>`：key: value 块，含 id、title、cwd、created/updated、events 数、状态、最后 stop_reason、model、usage 汇总、cost（可用时）与 stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。
- `oir session steer <ID> <TEXT...>`：在当前 turn 的下一个 step 边界（当前工具批之后、下次模型调用之前）注入一条 user 消息；会话空闲时行为同 `queue`。
- `oir session queue <ID> <TEXT...>`：当前 turn 结束后投递；daemon 会用它开始新一轮 turn。
- `oir session stop <ID>`：取消正在运行的 turn（`stop_reason: cancelled`）；会话仍可继续。

## Flags

| Flag                           | 说明                                                                                  |
| ------------------------------ | ------------------------------------------------------------------------------------- |
| `-m, --model <MODEL>`          | 从已配置 models 中选择模型（优先于 config 的 `model`；未知 id 报错并列出已配置 id）。 |
| `-s, --session <ID>`           | 新会话使用指定 id（已存在则报错）。                                                   |
| `--prompt-file <PATH>`         | 从文件读取 prompt：上限 16 MiB，`-` 读 stdin，空文件报错，并去掉末尾换行。            |
| `--output-format <FORMAT>`     | `text`（默认）/ `json` / `stream-json`。                                              |
| `--effort <EFFORT>`            | 推理强度：`low` / `medium` / `high` / `xhigh` / `max`。                               |
| `--fast`                       | fast 模式。                                                                           |
| `-h, --help` / `-v, --version` | 打印帮助 / 版本（`oir 0.0.1`）。                                                      |

`-p/--print`、`-c/--continue`、`--file` 与 `--no-save` 已移除（OIR-125）：prompt 改为位置参数，继续会话用 `oir session continue`。`--db` 已删除（OIR-30）、`--image` 已删除（OIR-68）、权限 flags `--read-only` / `-y` / `--yolo` 已删除（OIR-90，工具调用不再设 gate）：传任何已移除 flag 会以参数错误退出（exit 2）。

## 输出格式

- `text`（默认）：流式打印模型文本，结束时换行；错误打到 stderr（`oir: <msg>`）。
- `json`：运行结束后打印一行 result JSON：`type`、`session_id`、`model`、`model_name`、`stop_reason`、`is_error`、`error`、`result`、`report_path`、`steps`、`stats`、`usage`（`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`）与 `cost`（`input` / `output` / `cacheRead` / `cacheWrite` / `total`）。`stats` 由本 turn 的事件派生：`tool_calls` / `tool_errors`（外层 tool_use / tool_result 错误）、`inner_tool_calls` / `inner_tool_errors`（codemode 脚本内 `tools.*` 调用与错误）、`poll_calls`（`process` 的 `status`/`list`）、`retries`（模型请求重试）、`steps` 与 `stop_reasons`（每步 assistant stop_reason 计数）。
- `stream-json`：每个 Turn 事件一行 JSON（`text_delta` / `tool_call` / `tool_result` / `turn_end`），最后再打印一行 result JSON；警告与错误仍打到 stderr。

## 退出码

| 退出码 | 含义                                                                                                     |
| ------ | -------------------------------------------------------------------------------------------------------- |
| 0      | 成功（包括 `--help` / `--version`）。                                                                    |
| 1      | 运行错误：Turn 失败（非 text 格式仍先打印带 `is_error: true` 的 result JSON）、未知会话、无运行中 turn。 |
| 2      | 配置 / 参数错误：参数解析失败、flag 冲突、配置加载失败、无 prompt 进入交互模式。                         |
| 130    | turn 被 `oir session stop` 取消。                                                                        |

交互模式尚未接线：不传 prompt（也不用 `session new` / `session continue`）时打印 `oir: interactive mode not wired yet` 并以退出码 2 结束。

flag 覆盖的配置键见 [配置指南](/zh/docs/configuration/)。
