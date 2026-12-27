---

title: Peer 同事
description: 把外部 coding harness（ACP）或另一个 oir session 当同事调用：peer_prompt / peer_steer / peer_kill、后台 peer job 与 peer-result 报告、并发上限。
order: 6
section: peer
---

# Peer 同事

peer 是运行在 oir 之外的 coding agent（外部 harness，或另一个 oir session）：它有自己的循环、上下文、工具和模型。主 agent 通过 `peer_prompt` / `peer_steer` / `peer_kill` 三个工具像调用同事一样派活——在 codemode 脚本里用 `tools.peer_prompt({...})` 调用。

没有配置任何 peer 模板时，这三个工具不会出现在工具面里。

## 支持的 peer 类型

模板的 `type` 字段决定 peer 的种类：

| 类型        | 是什么                                            | 状态             |
| ----------- | ------------------------------------------------- | ---------------- |
| `type: acp` | 外部 coding harness，经 ACP（stdio JSON-RPC）接入 | 已支持           |
| `type: oir` | 同一个 daemon 里、不同模型的新 oir session        | 已支持（第一版） |

模板的位置、字段与示例见 [Peer 模板](/zh/docs/peer-templates/)。

## 三个工具

| 工具          | 字段                                                   | 作用                                                                                                                                                   |
| ------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `peer_prompt` | `task`（必填）、`job_id`（可选）、`peer`（新开时必填） | 不带 `job_id` 新开一个 peer job；带 `job_id` 给已结束的 job 继续同一 session（上下文保留）                                                             |
| `peer_steer`  | `task`、`job_id`（都必填）                             | 给运行中的 job 追加指令：`type: oir` peer 在当前 turn 的下一步边界注入；`type: acp` peer 排队到当前 turn 结束时作为下一轮发送，回执带 `fallback: true` |
| `peer_kill`   | `job_id`（必填）                                       | 取消 job 的当前 turn（session 保留，仍可续跑）；对空闲 job 是幂等空操作                                                                                |

- 新开的 job 始终在后台运行：调用立即返回 JSON ack（带 `job_id`、`peer`、`status: "running"`），不阻塞当前步骤。
- job 完成时，结果以 `<peer-result job-id="…">` 在下一个 step 边界注入父会话，内容包含 `status`、最后的 assistant 文本 `report`、`transcript_path` 与 `usage`。
- 带 `job_id` 调用 `peer_prompt` 时如果 job 还在运行会报错并提示改用 `peer_steer`；对空闲 job 调用 `peer_steer` 会报错并提示改用 `peer_prompt`。
- 模型、努力程度与模式只在模板里配置，工具参数里没有这些字段。

## 并发上限

同时运行的 peer job 数上限由配置项 `peer_max_parallel` 控制（默认 4），与子 agent 的上限相互独立。达到上限时，新的 `peer_prompt` 立即报错，不排队。

## oir peers

`oir peers` 列出当前生效的全部 peer 模板（名字、类型、命令、描述、模型），以及解析失败的模板文件错误行:

```console
$ oir peers
agy acp agy acp --dangerously-skip-permissions agycode（helium low） gemini-helium-low
```

## 记录

每个 peer job 在 store 里有独立的 session 记录（模板、每轮状态与报告、transcript 路径、usage）。`type: oir` 的 job 本身就是一个普通 oir session（session id 即 job id，`oir session list` 可见，`agent` 为 `peer:<模板名>`），它照常在自己的 session 里记事件；`type: acp` 的 job session 只记 peer 事件。过程输出保存在 `<temp_dir>/oir/peer-<job_id>-transcript.jsonl`；peer 的 token 用量单独记账（标记为 external），不进主会话的上下文或费用合计。空闲的 peer session 不回收；daemon 退出时所有 peer 子进程都会被终止。

## 限制

- `type: oir` 第一版只在同一个 daemon 内生效：cwd 继承父会话，不支持跨主机、另一个 daemon，也不支持挂到已有 session；父会话不在 daemon 里运行时（如无 daemon 的直跑）会报错。
- `type: acp` 之外的其他接入方式（如 shadow-agent）不在当前版本内。
- `type: acp` 的 `peer_steer` 是排队语义（当前 turn 结束后再发送），不是在当前 turn 中途注入。
- job 的子进程死亡后会尝试用 `session/load` 恢复同一 session；harness 不支持时报错并提示新开 job。
- ACP 的 permission 请求一律自动允许——请只把模板指向你信任的 harness 与工作目录。
