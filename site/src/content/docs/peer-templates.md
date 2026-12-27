---

title: Peer 模板
description: "peer 模板的位置与 frontmatter 字段，附 type: acp（agy、opencode）与 type: oir（同 daemon 的另一个 oir session）示例。"
order: 7
section: peer
---

# Peer 模板

每个 peer 由一个 markdown 模板定义：文件名去掉 `.md` 就是 peer 名，正文是这个 peer 的角色 prompt。模板放在全局配置目录的 `peers/` 下（默认 `~/.config/oir/peers/`，解析规则见 [配置目录与 Schema](/zh/docs/config-location/)），项目层的 `<cwd>/.oir/peers/*.md` 覆盖同名全局模板。

frontmatter 是严格解析的：未知字段（包括拼写错误）或无法识别的 `type` 会让这个模板文件解析失败——它被排除出工具面，`oir peers` 把它列为错误行，`peer_prompt` 点名它时报出解析错误；不影响其它模板和会话。

正文只在第一次调用时与 task 一起发送（角色 prompt + task 两条消息），之后只发送 task。

## 字段

| 字段              | 说明                                                                                                                    |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `type`            | peer 类型（必填）：`acp`（外部 harness）或 `oir`（同 daemon 的另一个 oir session）                                      |
| `description`     | 一行描述（必填），出现在 `oir peers` 列表与工具说明里                                                                   |
| `model`           | 模型 id（可选），连接时按 harness 支持的方式应用；`type: oir` 用它指定另一个模型                                        |
| `effort` / `mode` | 努力程度 / 会话模式（可选），仅当 harness 暴露对应配置项时应用；`type: oir` 的 `effort` 直接作为 peer session 的 effort |
| `command`         | harness 启动命令（argv 列表，`type: acp` 必填且不能为空；`type: oir` 不允许出现）                                       |
| `env`             | 给子进程追加的环境变量（map，可选，`type: acp`；`type: oir` 不允许出现）                                                |

## `type: acp`：外部 harness

经 ACP（stdio JSON-RPC）接入外部 coding harness：oir 启动 `command`，完成 `initialize` / `session/new`，按 harness 暴露的配置项应用 `model` / `effort` / `mode`，然后发 `session/prompt`。

agy（已实测）：

```markdown
---

type: acp
command: ["agy", "acp", "--dangerously-skip-permissions"]
model: gemini-helium-low
description: agycode（helium low）
---

你是一个实现工程师。收到 task 后直接完成，最后交一份简短报告。
```

opencode（已实测）：

```markdown
---

type: acp
command: ["opencode", "acp"]
model: magpie/group/flash
mode: build
description: opencode 写码/跑测试
---

你是一个实现工程师。收到 task 后直接改代码，最后交一份简短报告。
```

## `type: oir`：另一个 oir session

在同一个 daemon 里按模板的 `model` / `effort` 新开一个 oir session 当 peer：cwd 继承父会话，job id 就是 peer session id，正文（角色 prompt）与首条 task 一起作为第一轮 prompt 发送，之后只发 task。`model` 与 `effort` 可选（不写就用默认模型）；`command` / `mode` / `env` 不允许出现，写了会判为解析错误。`oir peers` 列表里这类模板的 command 列显示 `-`。

```markdown
---

type: oir
description: 同 daemon 的另一个模型（reviewer）
model: deepseek-flash
effort: high
---

你是一个 code reviewer。收到 task 后直接完成，最后交一份简短报告。
```
