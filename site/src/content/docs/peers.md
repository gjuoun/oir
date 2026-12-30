---

title: Peer 同事
description: 把外部 coding harness（ACP）当同事调用：peer_prompt / peer_steer / peer_kill、后台 peer job 与 peer-result 报告、并发上限。
order: 6
section: peer
---

# Peer 同事

peer 是具有独立循环、上下文、工具与模型的外部 coding agent。主 agent 用 `peer_prompt` 派活，像调用同事一样；结果以 `<peer-result>` 在后续步骤回到父会话。

```ts
const ack = await tools.peer_prompt({ task: "给 parser 模块补上单元测试" });
log({ ack });
```

## 三个工具

- `peer_prompt`：新开一个 job（立即返回带 `job_id` 的 ack，job 在后台运行），或带 `job_id` 续跑一个已结束的 job。
- `peer_steer`：给运行中的 job 追加指令。
- `peer_kill`：取消 job 的当前轮；session 保留，之后仍可用 `peer_prompt` 续跑。

参数：`peer_prompt` 收 `task`（必填）、`job_id`、`workdir`、`name`、`timeout_ms`；`peer_steer` 收 `task` 与 `job_id`；`peer_kill` 收 `job_id`。

没有有效 peer 模板时，这三个工具不会出现在工具面里。模板的位置与字段见 [Peer 模板](/zh/docs/peer-templates/)。模型、努力程度与模式只在模板里配置，工具参数里没有这些字段。

ack 的字段、steer 的送达规则、并发上限、记录路径与注册表上限等运行细节见 [工作原理](/zh/docs/architecture/)。

## oir peers

`oir peers` 列出当前生效的全部 peer 模板，每行一个，字段用 `|` 分隔：`名字 | 类型 | [cmd: … | ]desc: … | [model: … | ][effort: …]`。解析失败的模板列为 `<name> ERROR <message>` 行，退出码仍为 0。

```console
$ oir peers
agy | acp | cmd: agy acp --dangerously-skip-permissions | desc: agycode（helium low） | model: gemini-helium-low
```

## 信任与安全

- 项目层 `<cwd>/.oir/peers/*.md` 不允许任何 peer 模板。`type: acp` 会执行外部命令并继承 daemon 环境，只允许放在用户层配置目录的 `peers/`。项目层出现会作为 ERROR 被拒绝，并且覆盖同名全局模板（fail-closed）。
- ACP 子进程继承 daemon 的环境变量，再叠加模板里的 `env`。
- ACP 的 permission 请求自动选 allow 选项。请只把模板指向你信任的 harness 与工作目录。

进程级的限制与恢复规则（session 恢复、peer 无 session 租约）见 [工作原理](/zh/docs/architecture/)。
