---

title: CLI 参考
description: 全部 flags、子命令、输出格式与退出码。
order: 10
section: config
---

# CLI 参考

`oir` 解析 CLI 参数、加载配置并把每条 prompt 运行发给本地 daemon；`oir session ...` 管理并控制会话，`oir serve` 开关 daemon；`-i/--interactive` 进入交互模式。

## 用法

```
oir [OPTIONS] [PROMPT]
oir -i [PROMPT]
oir session list
oir session show <ID>
oir session steer <ID> <TEXT...>
oir session queue <ID> <TEXT...>
oir session stop <ID>
oir serve <start|stop|restart|status>
oir init
oir setup
```

PROMPT 是位置参数（多个位置参数以空格拼接）；`-` 读 stdin。

- `oir init`：非交互地把带占位符的模板配置写到配置目录的 `config.json` 并打印路径（agent 与脚本用），随后按[配置](/zh/docs/configuration/)填好 API key 与 model；已有 provider/model 配置时不覆盖，直接提示已配置。
- `oir setup`：可反复运行，在终端里交互式追加配置 provider：选 API 类型、provider 名字（与已有同名时提示改名或输入 `overwrite` 确认覆盖）、`base_url`、API key 或环境变量名，然后自动拉取该 provider 的模型列表并让你至少选一个（输入序号如 `1,3,5`；拉取失败或列表为空时退化为手动输入逗号分隔的 model id），把 provider 与选中的 model 合并写回 `config.json`（0600，人用），保留已有的其它 provider、model 与配置键；非终端运行时只打印指引并以退出码 2 结束。

默认 prompt 走**目录模式**：每个目录一个 session（首次自动创建，之后在该目录复用最近的会话）；`-g` / `--global` 使用跨目录共享的 global session；`--new` 换新 session（目录模式下为该目录新开一个，配 `-g` 是重置 global session）；`--session <id>` 指定会话（存在就续用，不存在就用该 id 新建）；`--work-dir <path>` 指定本次运行的 cwd（session cwd 与 prompt/tool cwd 都用它）。

## Daemon 模式

每条 prompt 运行都经本地 daemon 执行；daemon 按配置目录隔离（不同配置目录各自一个 daemon），通过本地 Unix domain socket 通信（Windows 为命名管道，协议相同）。配置目录解析与 daemon 的 socket/pid/日志文件位置见 [配置目录与 Schema](/zh/docs/config-location/)。`--version` 与 `--help` 仍在本地处理（手写解析器，退出码：帮助/版本 0、用法错误 2）。

- daemon 首次调用自动拉起；后续调用复用同一进程。并发首调经配置目录下的 `daemon.lock` 串行化启动，只会有一个 daemon 绑定 socket，其余进程复用已就绪的 daemon。daemon 不在、上次被强杀留下 stale socket、或 `Run` 请求检测到二进制升级导致版本不一致时，客户端会清理并重新拉起（仅 `Request::Run` 携带版本并自动重试一次；控制子命令与 `serve` 不做版本校验）。
- daemon 常驻运行直到显式停止，没有空闲自动退出。用 `oir serve <start|stop|restart|status>` 开关或查询 daemon：`start` 拉起 daemon（已在运行则报告现有进程）并等 ready 后打印 pid/socket；`stop` 让 daemon flush 所有 store 后退出、等 socket 与 pid 文件消失；`restart` 先 stop 再 start；`status` 打印运行状态、pid、socket 路径与 CLI 二进制编译期版本（非向运行中 daemon 查询）。`serve` 不需要加载配置，只按配置目录定位 daemon（见 [配置目录与 Schema](/zh/docs/config-location/)）。
- daemon 由首个客户端拉起并继承其环境；`Run` 请求会携带客户端环境变量供配置解析，但 `bundle()` 的上下文指纹、控制子命令（`list` / `show` / `steer` / `queue` / `stop`，含空闲会话上由 `steer` / `queue` 拉起的 turn）以及工具子进程仍使用 daemon 进程的 cwd / 环境（已知限制）。
- CLI 没有进程内执行模式；所有 prompt 运行均经 daemon 执行。

## Session 子命令

- `oir session list`：每行一个会话（最多 1,000 条）：id、状态（`running` / `idle`）、created/updated 时间与标题（无标题时显示 cwd）。
- `oir session show <ID>`：key: value 块，含 id、title、cwd、created/updated、events 数、状态、最后 stop_reason、model、usage 汇总（落库不含缓存 token，`cache_read` / `cache_write` 恒为 0）、cost（可用时，不含缓存）与 stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。忽略多余尾部位置参数。
- `oir session steer <ID> <TEXT...>`：在当前 turn 的下一个 step 边界（当前工具批之后、下次模型调用之前）注入一条 user 消息（多个 `<TEXT...>` 以空格拼接，`-` 读 stdin）；会话空闲时行为同 `queue`。
- `oir session queue <ID> <TEXT...>`：当前 turn 结束后投递（多个 `<TEXT...>` 以空格拼接，`-` 读 stdin）；daemon 会用它开始新一轮 turn。
- `oir session stop <ID>`：取消正在运行的 turn 并清空待投递 `steer` / `queue`（自身退出 0，空闲则退出 1；被取消的运行进程以 `stop_reason: cancelled`、退出码 130 结束）；会话仍可继续。忽略多余尾部位置参数。

`session list` / `show` / `steer` / `queue` / `stop` 也支持 `--output-format json|stream-json`，输出 `sessions` / `session` / `ack` JSON 行。

## Flags

| Flag                           | 说明                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-m, --model <MODEL>`          | 从已配置 models 中选择模型（优先于 config 的 `model`；未知 id 报错并列出已配置 id）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `-g, --global`                 | Global 模式：所有目录共用同一个 global session；cwd 与上一轮不同时往会话里追加一条 `cwd changed: <old> → <new>` 的 user message（只有 global 模式有）。                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `--new`                        | 换新 session：目录模式下为该目录新开一个；配 `-g` 时重置 global session。与 `--session` 冲突。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `-s, --session <ID>`           | 指定会话：存在就续用，不存在就用这个 id 新建。与 `--global` / `--new` 冲突。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `--work-dir <PATH>`            | 指定本次运行的 working directory（session cwd 与 prompt/tool cwd 都用它）；目录不存在或不是目录报错退出 2；只能用于 prompt 运行。                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `--prompt-file <PATH>`         | 从文件读取 prompt：上限 16 MiB，`-` 读 stdin，拒绝空文件、纯空白与非法 UTF-8，并去掉末尾换行。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `--output-format <FORMAT>`     | `text`（默认）/ `json` / `stream-json`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `--effort <EFFORT>`            | 推理强度：`low` / `medium` / `high` / `xhigh` / `max`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `--fast`                       | fast 模式。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `-i, --interactive`            | 交互模式：同一 session 上打印 `› ` 读一行并跑一个 turn，流式打印回复（轻量 markdown 渲染：标题、`**bold**`、`*italic*`、行内代码、代码围栏、列表、引用、链接；TTY 下着色，`NO_COLOR` 时纯文本）；每次 tool 调用在 stdout 打印 `✓ <tool> {params}` 并按终端宽度（`COLUMNS`，默认 80）折行、不截断，codemode 的内层 `tools.*` 调用逐个打印、外层只打印 `✓ codemode`；TTY 下行编辑支持 Alt/Ctrl+←/→ 词跳转、Home/End、Ctrl-A/E/U/K/W 与 ↑/↓ 历史，管道输入保持逐行读取；`exit` / EOF（Ctrl-D）退出码 0；带 prompt 时先跑 prompt 再进循环；只支持 text 输出（其它格式报错退出 2）。 |
| `-h, --help` / `-v, --version` | 打印帮助 / 版本（`oir 0.0.2`）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

`-p/--print`、`-c/--continue`、`--file` 与 `--no-save` 已移除（OIR-125）：prompt 改为位置参数，指定会话用 `--session <ID>`。`--db` 已删除（OIR-30）、`--image` 已删除（OIR-68）、权限 flags `--read-only` / `-y` / `--yes` / `--yolo` 已删除（OIR-90，工具调用不再设 gate）：传任何已移除 flag 会以参数错误退出（exit 2）。

## 交互模式

`-i` / `--interactive` 在终端里循环：打印提示符 `› ` → 读一行 → 在同一个 session 上跑一个 turn → 流式打印 assistant 文本 → 等下一行。`exit` 或 EOF（Ctrl-D）退出，退出码 0。assistant 文本按行做轻量 markdown 渲染（标题、`**bold**`、`*italic*`、行内代码、代码围栏、列表、引用、`[text](url)` → `text (url)`），流式仍逐行输出；stdout 是 TTY 且未设置 `NO_COLOR` 时带 ANSI 着色，否则纯文本。每次 tool 调用在 stdout 打印 `✓ <tool> {params}`（如 `✓ read {"path":"src/main.rs"}`），按终端宽度折行（宽度取 `COLUMNS` 环境变量，拿不到或非法时用默认 80，不截断、续行缩进两格）；codemode 脚本内的每次内层 `tools.*` 调用（如 `tools.bash`）也逐个打印，外层 codemode 只打印 `✓ codemode`（不再打印整段脚本）。终端（TTY）下的行编辑：Alt+←/→ 与 Ctrl+←/→ 按词跳转，←/→ 移动，Home/End（或 Ctrl-A/E），Ctrl-U/K/W 删除，退格/Delete，↑/↓ 翻本会话历史；非 TTY（管道）保持逐行读取行为不变。

带 prompt（或 `--prompt-file`）时先跑这个 prompt 再进入循环；`-g`/`--global`、`--new`、`--session <id>`、`--work-dir`、`--model`、`--effort`、`--fast` 照常生效（首轮解析出的 session 在整个循环里复用）。`-i` 只支持 `--output-format text`（json / stream-json 报错退出 2），也不能与子命令一起用。

## 输出格式

- `text`（默认）：流式打印模型文本，结束时换行；错误打到 stderr（`oir: <msg>`）。
- `json`：运行结束后打印一行 result JSON：`type`、`session_id`、`model`、`model_name`、`stop_reason`、`is_error`、`error`、`result`、`report_path`、`steps`、`stats`、`usage`（`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`）与 `cost`（`input` / `output` / `cacheRead` / `cacheWrite` / `total`）。`stats` 由本 turn 的事件派生：`tool_calls` / `tool_errors`（外层 tool_use / tool_result 错误）、`inner_tool_calls` / `inner_tool_errors`（codemode 脚本内 `tools.*` 调用与错误）、`poll_calls`（`process` 的 `status`/`list`）、`retries`（模型请求重试）、`steps` 与 `stop_reasons`（每步 assistant stop_reason 计数）。
- `stream-json`：每个 Turn 事件一行 JSON（`text_delta` / `tool_call` / `tool_result` / `turn_end`），最后再打印一行 result JSON；警告与配置错误仍打到 stderr，运行时错误仅在 `text` 模式打印到 stderr。

## 退出码

| 退出码 | 含义                                                                                                                                                                                       |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 0      | 成功（包括 `--help` / `--version`）。                                                                                                                                                      |
| 1      | 运行错误：Turn 失败（非 text 格式仍先打印带 `is_error: true` 的 result JSON；但 Turn 开始前的失败如 `no model configured` 不打印 result 或 stderr，直接退出 1）、未知会话、无运行中 turn。 |
| 2      | 配置 / 参数错误：参数解析失败、flag 冲突、配置加载失败、无 prompt 且未传 `-i`。                                                                                                            |
| 130    | turn 被 `oir session stop` 取消。                                                                                                                                                          |

不传 prompt 且未传 `-i` 时打印 `oir: no prompt (use -i for interactive mode)` 并以退出码 2 结束。

flag 覆盖的配置键见 [配置指南](/zh/docs/configuration/)。
