---

title: CLI 参考
description: print mode（-p）、全部 flags、子命令、输出格式、退出码与交互模式。
order: 11
section: config
---

# CLI 参考

`oir` 为 **print mode**（`-p` / `--print`）而生：跑一个 turn、按 `--output-format` 输出并退出，适合脚本、管道与上层 agent 调用；不传 `-p` 时默认进入交互循环。每条 prompt 运行都经本地轻量 daemon 执行；`oir session ...` 管理并控制会话，`oir serve` 开关 daemon。

## 用法

```text
oir [OPTIONS] [PROMPT...]
oir session list
oir session show <ID>
oir session steer <ID> <TEXT...>
oir session queue <ID> <TEXT...>
oir session stop <ID>
oir serve <start|stop|restart|status|list>
oir init
oir peers
oir ui
```

`PROMPT` 是位置参数（多个位置参数以空格拼接）；`-` 读 stdin。

- `oir -p`（print mode）：核心用法，跑一个 turn 后退出，不进入循环。支持 `--output-format text|json|stream-json` 与 `--prompt-file`。后台 job 完成后唤醒的后续 turn 在同一 `-p` 运行里继续跑，**每个唤醒轮次各输出一条 result**（`json` 每轮一行，`stream-json` 每轮事件后接一行 result，`text` 逐轮打印文本）；有后台 job 时提前结束的 `end_turn` 照常触发 stop hooks 与 `turn_end` 通知，`poll_limit` 结束的 turn 仅触发 `turn_end` 通知（不跑 stop hooks）。
- `oir init`：非交互地把带占位符的模板配置写到配置目录的 `config.json` 并打印路径（agent 与脚本用），随后按 [配置指南](/zh/docs/configuration/) 填好 API key 与 model；已有 provider/model 配置时不覆盖，直接提示已配置。

默认每次运行新建一个 session；`-c` / `--continue` 继续当前目录最近的 session（没有就新建）；`-s/--session <id>` 带 id 时存在就续用、不存在就用该 id 新建，不带 id 时新建 session；`--work-dir <path>` 指定本次运行的 cwd（session cwd 与 prompt/tool cwd 都用它）。

## print mode 示例

```bash
# 文本输出（默认）
oir -p "总结这个仓库的布局"

# JSON 结果输出（适合脚本与上层 agent 解析）
oir -p --output-format json "检查当前目录并给出摘要"

# 流式 JSON 事件 + 最终 result 行
oir -p --output-format stream-json "找出未使用的配置键"

# 从文件或 stdin 读取 prompt（上限 16 MiB）
oir -p --prompt-file task.md
echo "修复编译错误" | oir -p --prompt-file -
```

## 安装脚本与平台

- `OIR_RELEASES_URL=...`：覆盖发布源，默认 `https://github.com/gjuoun/oir/releases`。
- 卸载：`curl -fsSL https://oir.qqntt.com/install.sh | sh -s -- --uninstall` 会先尝试停掉 daemon，再删除 `~/.local/bin/oir`（可用 `OIR_INSTALL_DIR` 指定其他目录）。配置与会话数据仍保留在 `~/.oir/profile/default`（其他 profile 在 `~/.oir/profile/<profile>`），需要的话自行删除。
- Windows x64：不走 POSIX 安装脚本，从 GitHub Releases 下载 `oir-windows-x64.exe` 放进 PATH。daemon 在 Windows 上用命名管道（`\\.\pipe\oir-<hash>`）通信，不生成 socket 文件；shell 工具需要 PATH 里有 `sh`，如 Git Bash 或 MSYS2。
## Daemon 模式

每条 prompt 运行都经本地轻量 daemon 执行（空闲 RSS 约 2 MB）；daemon 按配置目录隔离（不同配置目录各自一个 daemon），通过本地 Unix domain socket 通信（Windows 为命名管道，协议相同）。配置目录解析与 daemon 的 socket/pid/日志文件位置见 [配置目录与 Schema](/zh/docs/config-location/)。`--version` 与 `--help` 在本地处理（退出码：帮助/版本 0、用法错误 2）。

- daemon 首次调用自动拉起；后续调用复用同一进程。并发首调经配置目录下的 `daemon.lock` 串行化启动，只会有一个 daemon 绑定 socket，其余进程复用已就绪的 daemon。daemon 不在、上次被强杀留下 stale socket、或 `Run` 请求检测到二进制升级导致版本不一致时，客户端会清理并重新拉起（仅 `Run` 请求携带版本并自动重试一次；控制子命令与 `serve` 不做版本校验）。
- daemon 常驻运行直到显式停止，没有空闲自动退出。用 `oir serve <start|stop|restart|status|list>` 开关或查询 daemon：`start` 拉起 daemon（已在运行则报告现有进程）并等 ready 后打印 pid/socket；`stop` 让 daemon flush 所有 store 后退出、等 socket 与 pid 文件消失；`restart` 先 stop 再 start；`status` / `list` 打印运行状态、pid、socket 路径与 CLI 二进制编译期版本（非向运行中 daemon 查询），并在全局注册表 `~/.oir/daemon.json` 有条目时打印它的 pid/port/socket/version/started_at 与注册表路径。`serve` 不需要加载配置，只按配置目录定位 daemon。
- `oir ui`（需 `--features ui` 构建，即 `oir-ui-*` release 资产）：自动拉起当前 profile 的 daemon（没跑时），打印带 `#token=` 片段的 loopback panel URL 并在默认浏览器打开；panel 只读（GET + SSE），也可以打开页面后手填 daemon URL 与 token 连接。普通二进制运行 `oir ui` 报告缺少 `ui` feature 并退出 1。细节见 [HTTP 与 SSE 只读 API](/zh/docs/http-api/) 的 Web panel 章节。
- daemon 还在 `127.0.0.1` 上开只读 HTTP+SSE API（端口由系统分配，token 在 `~/.oir/daemon.json` 与配置目录的 `daemon.json` 里，也可用 `OIR_API_TOKEN` 指定），路由、鉴权、`Last-Event-ID` 续传与心跳见 [HTTP 与 SSE 只读 API](/zh/docs/http-api/)。
- daemon 由首个客户端拉起并继承其环境；`Run` 请求会携带客户端环境变量供配置解析，但预组装系统提示的上下文指纹、控制子命令（`list` / `show` / `steer` / `queue` / `stop`）以及工具子进程仍使用 daemon 进程的 cwd / 环境（已知限制）。
- CLI 没有进程内执行模式；所有 prompt 运行均经 daemon 执行。
- 断开 = Run 连接进行中的 abort：客户端断开 `Run` 连接（含 Ctrl-C 丢连接）时，daemon 立即把该 session 标记为 stopped、杀光其名下全部 job（含 notify=false 与子孙 job）并丢弃 pending，**不**再启动 detached 唤醒轮；控制连接（`list/show/steer/queue/stop` 等）断开不受影响。重连新 `Run` 会清掉 stopped 标记。
- 重启丢 job：job 注册表只在内存里、不落盘；daemon 重启后此前所有活 job 全部丢失，其遗留进程组也不由 daemon 代管（正常 `serve stop` 会同步杀掉全部活 bash 进程组与 peer 子进程）。

## Session 子命令

- `oir session list`：每行一个会话（最多 1,000 条）：id、状态（`running` / `idle`）、created/updated 时间与标题（无标题时显示 cwd）。
- `oir session show <ID>`：key: value 块，含 id、title、cwd、created/updated、events 数、状态、最后 stop_reason、model、usage 汇总（落库不含缓存 token，`cache_read` / `cache_write` 恒为 0）、cost（可用时，不含缓存）与 stats（tool_calls/tool_errors、inner_tool_calls/inner_tool_errors、poll_calls、retries、steps、stop_reasons）。忽略多余尾部位置参数。
- `oir session steer <ID> <TEXT...>`：在当前 turn 的下一个 step 边界（当前工具批之后、下次模型调用之前）注入一条 user 消息（多个 `<TEXT...>` 以空格拼接，`-` 读 stdin）；会话没有活着的 runner 时（空闲）直接报错，提示用 `oir -s <ID> -p "…"` 续跑（steer/queue 同）。子会话（subagent/peer job 的 session）空闲时拒绝 steer/queue，提示改用 `agent_prompt`/`peer_prompt` 续跑；运行中的子会话可 steer，但 `queue` 直接报错（子 session 没有 follow-up 循环，文本不会被投递）。
- `oir session queue <ID> <TEXT...>`：当前 turn 结束后投递（多个 `<TEXT...>` 以空格拼接，`-` 读 stdin）；会话没有活着的 runner 时（空闲）直接报错，提示用 `oir -s <ID> -p "…"` 续跑。子会话的 queue 拒绝规则同 steer（见上）。
- `oir session stop <ID>`：取消正在运行的 turn 并清空待投递 `steer` / `queue`（自身退出 0，空闲则退出 1；被取消的运行进程以 `stop_reason: cancelled`、退出码 130 结束）；只剩活 job（无活 run）时同样 success 并杀光这些 job；级联递归杀其名下子 job 并丢弃 pending。stop 子 session 时父不被标记 stopped，父照常收到一条 cancelled 报告并被唤醒；peer job 没有 daemon session 租约，`session stop <peer_job_id>` 会报 not running，终止 peer 请用 `peer_kill` / `job_kill`。会话仍可继续；忽略多余尾部位置参数。

`session list` / `show` / `steer` / `queue` / `stop` 也支持 `--output-format json|stream-json`，输出 `sessions` / `session` / `ack` JSON 行。

## Peer 子命令

- `oir peers`：列出当前生效的全部 peer 模板，每行一个，字段用 `|` 分隔（`名字 | 类型 | [cmd: … | ]desc: … | [model: … | ][effort: …]`；model / effort 缺省不显示该段），以及解析失败的模板错误行（`<name> ERROR <message>`）；模板与错误行都为空时输出 `(no peers configured)`；模板解析错误不影响退出码（仍为 0；配置目录本身加载失败才退出 2）。见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)。

## Flags

| Flag                           | 说明                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-p, --print`                  | 一次性模式（print mode）：跑一个 turn、按 `--output-format` 打印然后退出；必须带 prompt（或 `--prompt-file`），没带时报错退出 2。                                                                                                                                                                                                                                                                                   |
| `--output-format <FORMAT>`     | `text`（默认）/ `json` / `stream-json`；非 text 格式只在 `-p` 下可用，未传 `-p` 时报错退出 2。                                                                                                                                                                                                                                                                                                                      |
| `--prompt-file <PATH>`         | 从文件读取 prompt：上限 16 MiB，`-` 读 stdin，拒绝空文件、纯空白与非法 UTF-8，并去掉末尾换行。                                                                                                                                                                                                                                                                                                                      |
| `-m, --model <MODEL>`          | 从已配置 models 中选择模型（优先于 config 的 `model`；未知 id 报错并列出已配置 id）。                                                                                                                                                                                                                                                                                                                               |
| `-c, --continue`               | 继续当前目录最近的 session（没有就新建）。与 `--session` 冲突。                                                                                                                                                                                                                                                                                                                                                     |
| `-s, --session [<ID>]`         | 指定会话：带 ID 时存在就续用，不存在就用这个 id 新建；不带 ID 时新建 session。与 `--continue` 冲突。                                                                                                                                                                                                                                                                                                                |
| `--work-dir <PATH>`            | 指定本次运行的 working directory（session cwd 与 prompt/tool cwd 都用它）；目录不存在或不是目录报错退出 2；只能用于 prompt 运行。                                                                                                                                                                                                                                                                                   |
| `--profile <PROFILE>`          | 选择配置根 profile（`~/.oir/profile/<profile>`；preset 名自动剥 `oir-` 前缀，如 `oir-relay` → `relay`；缺省 `default`，也可用环境变量 `OIR_PROFILE`）；用于 prompt 运行（新 session / `-p`）以及 `init` / `serve` / `ui` / `peers` / `session list`；与 `-c` / `--continue` 或 `session steer/queue/stop/show` 同用报冲突退出 2，因为后者从 session 行记录的 profile 定位配置根与 daemon（没有 profile 下载命令）。 |
| `--effort <EFFORT>`            | 推理强度：`low` / `medium` / `high` / `xhigh` / `max`。                                                                                                                                                                                                                                                                                                                                                             |
| `--fast`                       | fast 模式。                                                                                                                                                                                                                                                                                                                                                                                                         |
| `-h, --help` / `-v, --version` | 打印帮助 / 版本（`oir 0.0.16`）。                                                                                                                                                                                                                                                                                                                                                                                   |

已移除的 flags（传入任一都会以参数错误退出，退出码 2）：`-g` / `--global`、`--new`、`--interactive` / `-i`（不传 `-p` 默认进交互，每次新建 session，继续用 `-c`/`--continue`，指定用 `-s`/`--session <ID>`）；`--file`、`--no-save`（prompt 为位置参数，读文件用 `--prompt-file`）；`--db`、`--image`；以及权限 flags `--read-only` / `-y` / `--yes` / `--yolo`（工具调用不再设 gate）。

## 输出格式

- `text`（默认）：流式打印模型文本，结束时换行；错误打到 stderr（`oir: <msg>`）。
- `json`：运行结束后打印一行 result JSON：`type`、`session_id`、`model`、`model_name`、`stop_reason`、`is_error`、`error`、`result`、`report_path`、`steps`、`stats`、`usage`（`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`）与 `cost`（`input` / `output` / `cacheRead` / `cacheWrite` / `total`）。`stats` 由本 turn 的事件派生：`tool_calls` / `tool_errors`（外层 tool_use / tool_result 错误）、`inner_tool_calls` / `inner_tool_errors`（codemode 脚本内 `tools.*` 调用与错误）、`poll_calls`（`job_list` 与 `job_status` 查询调用，外层工具调用与脚本内层调用合计）、`retries`（模型请求重试）、`steps` 与 `stop_reasons`（每步 assistant stop_reason 计数）。
- `stream-json`：每个 Turn 事件一行 JSON（`text_delta` / `tool_call` / `tool_result` / `turn_end`），最后再打印一行 result JSON；警告与配置错误仍打到 stderr，运行时错误仅在 `text` 模式打印到 stderr。

## 退出码

| 退出码 | 含义                                                                                                                                                                                       |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 0      | 成功（包括 `--help` / `--version`）。                                                                                                                                                      |
| 1      | 运行错误：Turn 失败（非 text 格式仍先打印带 `is_error: true` 的 result JSON；但 Turn 开始前的失败如 `no model configured` 不打印 result 或 stderr，直接退出 1）、未知会话、无运行中 turn。 |
| 2      | 配置 / 参数错误：参数解析失败、flag 冲突、配置加载失败、`-p` 未带 prompt、首次运行没有任何 provider/model 配置时打印配置指引并退出 2（此情形不进入 daemon）。                              |
| 130    | turn 被 `oir session stop` 取消。                                                                                                                                                          |

`-p` 未带 prompt（也无 `--prompt-file`）时打印 `oir: --print requires a prompt` 并以退出码 2 结束；不传 `-p` 且无 prompt 时直接进入交互循环。

## 交互模式

不传 `-p` 时，oir 默认在终端里循环：打印提示符 `› ` → 读输入 → 在同一个 session 上跑一个 turn → 流式打印 assistant 文本 → 等下一次输入。`exit` 或 EOF（Ctrl-D）退出，退出码 0。

- **输入（TTY）**：Enter 提交，Ctrl+J 或 Shift+Enter 换行（多行输入）；Alt+←/→ 与 Ctrl+←/→ 按词跳转，←/→ 移动，Home/End（或 Ctrl-A/E），Ctrl-U/K/W 删除，退格/Delete，↑/↓ 翻本会话历史；粘贴保留换行。Ctrl-C：有输入时清空当前输入；空输入按一次提示「再按一次退出」，再按一次退出 0；turn 运行中按 Ctrl-C 取消当前 turn（以 `cancelled` 结束，回到提示符，session 不变）。非 TTY（管道）保持逐行读取。
- **渲染（stdout 是 TTY 且未设置 `NO_COLOR` 时带 ANSI，否则纯文本）**：
  - 提交的 user 消息：整行宽的深蓝色背景块（左右各留一格，按终端宽度折行）。
  - assistant 文本：按行轻量 markdown 渲染（标题、`**bold**`、`*italic*`、行内代码、代码围栏、列表、引用、`[text](url)` → `text (url)`），流式逐行输出；GFM 管道表格渲染成圆角边框表格（表头加粗、列对齐）。
  - 工具调用：每次调用一块整行宽的灰色背景块，`✓ <tool> <参数>`（失败为 `✗`，绿/红，工具名加粗），参数按工具抽取主参数（read：路径 + 行号窗口；write/edit：路径；bash：折叠成一行的命令；job_list：无附加参数文本；job_status/job_kill：job_id；agent_prompt：task；agent_steer/agent_kill：task / job_id；其它与 MCP 工具：紧凑 JSON）；宽度取 `COLUMNS`（拿不到或非法时默认 80），折行不截断。codemode 脚本内的每次内层 `tools.*` 调用也逐行打印 ✓/✗，外层只显示 `✓ codemode`（不打印整段脚本）；外层工具失败时块后另起一行 `✗ <tool>: <首行错误>`。

带 prompt（或 `--prompt-file`）时先跑这个 prompt 再进入循环；`-c`/`--continue`、`--session [<id>]`、`--work-dir`、`--model`、`--effort`、`--fast` 照常生效（首轮解析出的 session 在整个循环里复用）。非 text 输出格式需要 `-p`（未传 `-p` 时 `json` / `stream-json` 报错退出 2）；`-p`、`-c`、`--session` 与 `--work-dir` 不能与子命令一起用。

flag 覆盖的配置键见 [配置指南](/zh/docs/configuration/)。
