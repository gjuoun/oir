---

title: Peer 同事
description: 把外部 coding harness（ACP）当同事调用：peer_prompt / peer_steer / peer_kill、后台 peer job 与 peer-result 报告、并发上限。
order: 6
section: peer
---

# Peer 同事

peer 是具有独立循环、上下文、工具与模型的 coding agent（外部 harness）。主 agent 通过 `peer_prompt` / `peer_steer` / `peer_kill` 三个工具像调用同事一样派活——在 codemode 脚本里用 `tools.peer_prompt({...})` 调用。

没有有效 peer 模板时，这三个工具不会出现在工具面里。

模板的 `type` 必须是 `acp`（经 ACP（stdio JSON-RPC）接入的外部 coding harness）。模板的位置、字段与示例见 [Peer 模板](/zh/docs/peer-templates/)。

## 三个工具

- 新开的 job 始终在后台运行：调用立即返回 JSON ack（带 `job_id`、`peer`、`status: "running"`），不阻塞当前步骤。
- 首轮 `session/prompt` 里发两个 text block（模板正文 role prompt + `task`；正文为空则只发 `task` 一个 block）；后续轮次只发 `task`。详见 [Peer 模板](/zh/docs/peer-templates/)。
- job 完成时，结果以 `<peer-result job-id="…">` 在下一个 step 边界注入父会话，JSON 内含 `status`、`report`、`transcript_path` 与 `usage`。`report` 是本轮 assistant 文本汇总（`agent_message_chunk` 拼接）。
- 带 `job_id` 调用 `peer_prompt` 时如果 job 还在运行会报错并提示改用 `peer_steer`；对非 running job 调用 `peer_steer` 会报错并提示改用 `peer_prompt`（带 `job_id`）。
- 模型、努力程度与模式只在模板里配置，工具参数里没有这些字段。
- `workdir`（可选，仅新开 job）：peer 的工作目录，即子进程 cwd 与 `session/new` 的 cwd。优先级为调用参数 > 父会话 cwd；相对路径相对父会话 cwd 解析，目录必须已存在（不存在或不是目录立即报错，不占并发槽位）；空白报错；带 `job_id` 续跑时忽略。
- `timeout_ms`（可选，新开与续跑都生效，从登记计时）：到期取消当前 turn 并只推一条终态 `outcome=timeout` 报告；不传则无超时。

`peer_steer` 把指令作为同一 session 的第二条 `session/prompt` 发出（harness 把当前 turn 交给它；若 harness 忙时拒绝，则在当前 prompt 结束后作为同一轮的下一条 prompt 重发）。指令送达运行中的轮次时 ack **不带** `fallback`；若此刻未在跑（如启动中/轮间/取消中）则回退排队并带 `fallback: true`；排队上限 64 条（超出报错）。

`peer_kill` 取消 job 的当前 turn（session 保留，仍可用 `peer_prompt` + `job_id` 续跑）；idle job 返回幂等 ack（`status: "idle"`）。缺 `job_id` 或未知 `job_id` 返回错误（`is_error`）；kill 连带递归终止该 job 名下的子 job（bash/agent/peer），并丢弃已排队的 fallback steer 与 stale pending（先清队列与 steer handle 再取消），排队 steer 之后不会再跑；父会话会收到一条 cancelled 报告（启动阶段被取消的 job 例外，其已排队 steer 以 error 报告丢弃）。

## 并发上限

同时运行的 peer job 数上限由配置项 `peer_max_parallel` 控制（默认 10），与子 agent 的上限相互独立。达到上限时，新开或续跑的 `peer_prompt` 立即报错，不排队。

## oir peers

`oir peers` 列出当前生效的全部 peer 模板，每行一个，字段用 `|` 分隔：`名字 | 类型 | [cmd: … | ]desc: … | [model: … | ][effort: …]`。`model` / `effort` 取模板里的值，没写时不显示该段（由 harness 自己的默认决定）。解析失败的模板列为 `<name> ERROR <message>` 行；模板解析错误不影响退出码（仍为 0；配置目录本身加载失败才退出 2）：

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode（helium low） | model: gemini-helium-low
```

## 记录

每个 peer job 在 store 里有独立的 session 记录（模板、每轮状态与报告、transcript 路径、usage），job session 只记 peer 事件。过程输出保存在 `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`，harness stderr 保存在同目录的 `peer-<job_id>-stderr.log`（私有 `0600`）；peer 的 `usage` 单独记账（标记为 external），**不进**父会话的 token / 费用合计，但 `usage` JSON 会出现在 `<peer-result>` 文本里。空闲的 peer session 默认保留以便续跑；注册表到 512 条上限时按 LRU 逐出最旧的空闲 job（并终止其子进程）；daemon 退出时所有 peer 子进程都会被终止。

## 信任与安全

- 项目层 `<cwd>/.oir/peers/*.md` 不允许任何 peer 模板；`type: acp` 会执行外部命令并继承 daemon 环境，只允许放在用户层配置目录的 `peers/`，项目层出现会作为 ERROR 被拒绝（并覆盖同名全局模板，fail-closed）。
- ACP 子进程继承 daemon 的环境变量，再叠加模板里的 `env`。
- ACP 的 permission 请求自动选 allow 选项（优先 `allow_always`，其次任意 `allow*`；没有 allow 选项时回 `cancelled`）——请只把模板指向你信任的 harness 与工作目录。

## 限制

- 旧的 `type: oir` 模板已删除：模板文件会报错并提示迁移——改用 `agents/*.md` 的 subagent 模板。
- `peer_steer` 以第二条 `session/prompt` 送达同一 session（ACP 没有专门的 steer 方法）：harness 交权时前一条 prompt 先以 `end_turn` 结束，本轮等 steer prompt 的响应再结算；harness 忙时拒绝该请求则在当前 prompt 结束后把指令作为同一轮的下一条 prompt 重发。`peer_kill` 取消当前 turn，连带递归终止该 job 名下的子 job，并丢弃已排队的 fallback steer 与 stale pending——排队 steer 之后不会再执行，父会话收到一条 cancelled 报告（启动阶段被取消的 job 例外，其排队 steer 以 error 报告呈现）。
- job 的子进程死亡后会尝试用 `session/load` 恢复同一 session；harness 不支持时报错并提示新开 job。
- peer job 没有 daemon session 租约，`oir session stop <peer_job_id>` 会报 not running；终止 peer 请用 `peer_kill` / `job_kill`。
