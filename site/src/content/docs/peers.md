---

title: Peer 同事
description: 把外部 coding harness（ACP）或另一个 oir session 当同事调用：peer_prompt / peer_steer / peer_kill、后台 peer job 与 peer-result 报告、并发上限。
order: 6
section: peer
---

# Peer 同事

peer 是具有独立循环、上下文、工具与模型的 coding agent（外部 harness，或同一个 daemon 里的另一个 oir session）。主 agent 通过 `peer_prompt` / `peer_steer` / `peer_kill` 三个工具像调用同事一样派活——在 codemode 脚本里用 `tools.peer_prompt({...})` 调用。

没有有效 peer 模板时，或当前运行在 `type: oir` peer session 内部时，这三个工具不会出现在工具面里（`type: oir` peer 不能再开 peer）。

## 支持的 peer 类型

模板的 `type` 字段决定 peer 的种类：

| 类型        | 是什么                                            | 状态             |
| ----------- | ------------------------------------------------- | ---------------- |
| `type: acp` | 外部 coding harness，经 ACP（stdio JSON-RPC）接入 | 已支持           |
| `type: oir` | 同一个 daemon 里、不同模型的新 oir session        | 已支持（第一版） |

模板的位置、字段与示例见 [Peer 模板](/zh/docs/peer-templates/)。

## 三个工具

| 工具          | 字段                                                                                         | 作用                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------- | -------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `peer_prompt` | `task`（必填）、`job_id`（可选）、`peer`（新开时必填）、`workdir`（可选，新 job 的工作目录） | 不带 `job_id` 必须传 `peer` 新开一个 peer job；带 `job_id` 续同一 session（上下文保留）。同时传 `job_id` 和 `peer`、纯空白 `task` 或空串 `job_id` 都会报错                                                                                                                                                                                                                                         |
| `peer_steer`  | `task`、`job_id`（都必填）                                                                   | 给运行中的 job 追加指令：`type: oir` 运行中原生注入（下一步边界生效）；`type: acp` 把指令作为同一 session 的第二条 `session/prompt` 发出（harness 把当前 turn 交给它；若 harness 忙时拒绝，则在当前 prompt 结束后作为同一轮的下一条 prompt 重发）。指令送达运行中的轮次时 ack **不带** `fallback`；若此刻未在跑（如启动中/轮间/取消中）则回退排队并带 `fallback: true`；排队上限 64 条（超出报错） |
| `peer_kill`   | `job_id`（必填）                                                                             | 取消 job 的当前 turn（session 保留，仍可用 `peer_prompt` + `job_id` 续跑）；idle job 返回幂等 ack（`status: "idle"`）。缺 `job_id` 或未知 `job_id` 返回错误（`is_error`）；已排队的 fallback steer 在 kill 之后仍会作为下一轮执行（启动阶段被取消的 job 例外，其已排队 steer 以 error 报告丢弃）                                                                                                   |

- 新开的 job 始终在后台运行：调用立即返回 JSON ack（带 `job_id`、`peer`、`status: "running"`），不阻塞当前步骤。
- 首轮 prompt 会带上模板正文（role prompt）：`type: acp` 在首轮 `session/prompt` 里发两个 text block（正文为空则只发 `task` 一个 block）；`type: oir` 把正文与 `task` 拼成单条 prompt（`role` + 空行 + `task`；正文为空则只发 `task`）；后续轮次只发 `task`。详见 [Peer 模板](/zh/docs/peer-templates/)。
- job 完成时，结果以 `<peer-result job-id="…">` 在下一个 step 边界注入父会话，JSON 内含 `status`、`report`、`transcript_path` 与 `usage`。`report` 是本轮 assistant 文本汇总（`type: acp` 为 `agent_message_chunk` 拼接；`type: oir` 非错误结束时拼接各轮非空 result、以错误结束时取最后错误轮的错误文本；不保证只有最后一段）。
- 带 `job_id` 调用 `peer_prompt` 时如果 job 还在运行会报错并提示改用 `peer_steer`；对非 running job 调用 `peer_steer` 会报错并提示改用 `peer_prompt`（带 `job_id`）。
- 模型、努力程度与模式只在模板里配置，工具参数里没有这些字段。
- `workdir`（可选，仅新开 job）：peer 的工作目录——`type: acp` 用它作子进程 cwd 与 `session/new` 的 cwd，`type: oir` 用它作 peer session 的 cwd。优先级为调用参数 > 模板 frontmatter `workdir` > 父会话 cwd；相对路径相对父会话 cwd 解析，目录必须已存在（不存在或不是目录立即报错，不占并发槽位）；空串报错；带 `job_id` 续跑时忽略。

## 并发上限

同时运行的 peer job 数上限由配置项 `peer_max_parallel` 控制（默认 10），与子 agent 的上限相互独立。达到上限时，新开或续跑的 `peer_prompt` 立即报错，不排队。

## oir peers

`oir peers` 列出当前生效的全部 peer 模板，每行一个，字段用 `|` 分隔：`名字 | 类型 | [cmd: … | ]desc: … | [model: … | ][effort: …]`。`type: oir` 没有 `cmd` 段；`model` / `effort` 取模板里的值，`type: oir` 模板没写时显示配置里的全局默认（`model` / `effort`），`type: acp` 模板没写时不显示该段（由 harness 自己的默认决定）。解析失败的模板列为 `<name> ERROR <message>` 行；模板解析错误不影响退出码（仍为 0；配置目录本身加载失败才退出 2）：

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode（helium low） | model: gemini-helium-low
helper | oir | desc: 本地 oir peer（同 daemon，独立 session） | model: group/flash | effort: high
```

## 记录

每个 peer job 在 store 里有独立的 session 记录（模板、每轮状态与报告、transcript 路径、usage）。`type: oir` 的 job 本身是一个普通 root oir session（`oir session list` 可见，session id 即 `job_id`，数据库 `sessions.agent` 列为 `peer:<模板名>`，`oir session list` 的标题列显示 `peer <模板名>`），但**不会**被 `oir -c` 当作该目录的最近会话，内部也不声明 peer 工具（不能再开 peer）；`type: acp` 的 job session 只记 peer 事件。过程输出保存在 `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`，harness stderr 保存在同目录的 `peer-<job_id>-stderr.log`（私有 `0600`）；peer 的 `usage` 单独记账（标记为 external），**不进**父会话的 token / 费用合计，但 `usage` JSON 会出现在 `<peer-result>` 文本里。空闲的 peer session 默认保留以便续跑；注册表到 512 条上限时按 LRU 逐出最旧的空闲 job（并终止其子进程）；daemon 退出时所有 peer 子进程都会被终止。

## 信任与安全

- 项目层 `<cwd>/.oir/peers/*.md` 只允许 `type: oir`（纯 prompt，与项目层 subagent 模板同级）；`type: acp` 会执行外部命令并继承 daemon 环境，只允许放在用户层配置目录的 `peers/`，项目层出现会作为 ERROR 被拒绝。项目层同名 `type: oir` 模板仍会覆盖全局模板。
- ACP 子进程继承 daemon 的环境变量，再叠加模板里的 `env`。
- ACP 的 permission 请求自动选 allow 选项（优先 `allow_always`，其次任意 `allow*`；没有 allow 选项时回 `cancelled`）——请只把模板指向你信任的 harness 与工作目录。

## 限制

- `type: oir` 第一版只在同一个 daemon 内生效：cwd 默认继承父会话（可用模板 `workdir` 或调用参数 `workdir` 覆盖，续跑忽略），不支持跨主机、另一个 daemon，也不支持挂到已有 session；只能由 daemon 内的父会话调用（CLI 的所有 prompt 运行都经 daemon）；父会话没有 daemon 宿主时报错。
- `type: oir` peer 内部不能再开 peer（不声明 peer 工具）。
- `type: acp` 之外的其他接入方式（如 shadow-agent）不在当前版本内。
- `type: acp` 的 `peer_steer` 以第二条 `session/prompt` 送达同一 session（ACP 没有专门的 steer 方法）：harness 交权时前一条 prompt 先以 `end_turn` 结束，本轮等 steer prompt 的响应再结算；harness 忙时拒绝该请求则在当前 prompt 结束后把指令作为同一轮的下一条 prompt 重发。`peer_kill` 只取消当前 turn，已排队的 fallback steer 仍会在下一轮执行（启动阶段被取消的 job 例外）。
- job 的子进程死亡后会尝试用 `session/load` 恢复同一 session；harness 不支持时报错并提示新开 job。
