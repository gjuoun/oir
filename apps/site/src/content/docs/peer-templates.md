---

title: Peer 模板
description: "peer 模板的位置与 frontmatter 字段，附 type: acp（agy、opencode）示例。"
order: 7
section: peer
---

# Peer 模板

每个 peer 由一个 markdown 模板定义：文件名去掉 `.md` 就是 peer 名，正文是这个 peer 的角色 prompt。模板放在全局配置目录的 `peers/` 下（默认 `~/.oir/profile/default/peers/`，解析与缓存指纹规则见 [配置目录与 Schema](/zh/docs/config-location/)）。项目层的 `<cwd>/.oir/peers/*.md` 一律被拒绝（见下文「信任与安全」），且同名项目模板会覆盖全局模板的结果。

覆盖采用 **fail-closed** 规则：项目层同名模板被拒绝时，该 peer 名直接报错（**不会**回退到全局模板）。

frontmatter 是严格解析的。解析失败的模板会被排除出工具面，解析规则与错误表现见 [配置指南](/zh/docs/configuration/)。

首轮 prompt：`type: acp` 首轮 `session/prompt` 里包含两个 text block（角色 prompt 正文 + `task`；正文为空时只发 `task` 一个 block）；之后轮次都只发 `task`。

## 字段

| 字段              | 说明                                                                                 |
| ----------------- | ------------------------------------------------------------------------------------ |
| `type`            | peer 类型（必填）：`acp`（外部 harness）                                             |
| `description`     | 一行描述（必填），出现在 `oir peers` 列表与工具说明里                                |
| `model`           | 模型 id（可选），连接时按 harness 支持的方式应用                                     |
| `effort` / `mode` | 努力程度 / 会话模式（可选），仅当 harness 暴露对应配置项时应用                       |
| `command`         | harness 启动命令（flow list，必填且首元素非空；支持 `\"` 转义与 `""` 空 argv 元素）  |
| `env`             | 给子进程追加的环境变量（flow map，如 `{KEY: "value"}` 或 `{}`，可选；空值/块式报错） |

## 信任与安全

- 项目层 `<cwd>/.oir/peers/*.md` 不允许任何 peer 模板：唯一的 peer 类型 `acp` 会执行外部命令并继承 daemon 环境，只允许放在用户层配置目录的 `peers/`，项目层出现会直接报 ERROR（并覆盖同名全局模板，fail-closed）。
- `type: acp` 子进程继承 daemon 的环境变量，再叠加模板里的 `env`。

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
