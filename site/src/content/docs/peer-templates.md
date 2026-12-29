---

title: Peer 模板
description: "peer 模板的位置与 frontmatter 字段，附 type: acp（agy、opencode）与 type: oir（同 daemon 的另一个 oir session）示例。"
order: 7
section: peer
---

# Peer 模板

每个 peer 由一个 markdown 模板定义：文件名去掉 `.md` 就是 peer 名，正文是这个 peer 的角色 prompt。模板放在全局配置目录的 `peers/` 下（默认 `~/.config/oir/peers/`，解析与缓存指纹规则见 [配置目录与 Schema](/zh/docs/config-location/)），项目层的 `<cwd>/.oir/peers/*.md` 覆盖同名全局模板（两层目录都会纳入 daemon 配置缓存指纹，扩展名大小写不敏感、跟随 symlink、悬空 symlink 也进缓存指纹）。

覆盖采用 **fail-closed** 规则：项目层同名模板解析失败时，该 peer 名直接报错（**不会**回退到全局模板）；全局模板解析失败但项目层同名模板合法时，以项目层为准。

frontmatter 是严格解析的，以下情况都会让该模板文件解析失败——它被排除出工具面，`oir peers` 把它列为 `<name> ERROR <message>` 错误行（退出码仍为 0），`peer_prompt` 点名它时报出解析错误，不影响其它模板和会话：

- 必须以 `---` 开头、以 `---` 闭合；正文作为角色 prompt。
- 未知 key（包括拼写错误）、无法识别的 `type`、缺少必填的 `description`。
- 非空且无冒号的行、重复的 key。
- `type: acp` 的 `env` 必须写成 flow map（`env: {KEY: "value"}` 或 `env: {}`），key 可加引号（如 `{"FOO": "bar"}`）；空值/空白值、重复 key、空 key、逗号空洞、块式写法都会报错。
- `type: acp` 的 `command` 必须是 flow list，且第一个元素（程序名）非空；双引号字符串支持 `\"` 转义，允许 `""` 作为空 argv 元素；未加引号的值含 `[ ] { }`、引号后缺逗号都会报错。
- 模板文件必须是普通文件（解析 symlink 后）且不超过 1 MiB；同一目录下仅大小写不同的同名文件（如 `foo.md` 与 `foo.MD`，或 `Foo.md` 与 `foo.md`）会全部报错并都不可用。
- `type: oir` 只允许 `type` / `description` / `model` / `effort` / `workdir`；出现 `command` / `mode` / `env` 会报错。

首轮 prompt 拼接方式按类型区分，之后轮次都只发 `task`：

- `type: acp`：首轮 `session/prompt` 里包含两个 text block（角色 prompt 正文 + `task`；正文为空时只发 `task` 一个 block）。
- `type: oir`：首轮把角色 prompt 与 `task` 拼成一条 prompt（`role` + 空行 + `task`；正文为空时只发 `task`）。

## 字段

| 字段              | 说明                                                                                                                                                                                |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`            | peer 类型（必填）：`acp`（外部 harness）或 `oir`（同 daemon 的另一个 oir session）                                                                                                  |
| `description`     | 一行描述（必填），出现在 `oir peers` 列表与工具说明里                                                                                                                               |
| `model`           | 模型 id（可选），连接时按 harness 支持的方式应用；`type: oir` 用它指定另一个模型                                                                                                    |
| `effort` / `mode` | 努力程度 / 会话模式（可选），仅当 harness 暴露对应配置项时应用；`type: oir` 的 `effort` 直接作为 peer session 的 effort                                                             |
| `command`         | harness 启动命令（flow list，`type: acp` 必填且首元素非空；支持 `\"` 转义与 `""` 空 argv 元素；`type: oir` 不允许出现）                                                             |
| `env`             | 给子进程追加的环境变量（flow map，如 `{KEY: "value"}` 或 `{}`，可选，`type: acp`；空值/块式报错；`type: oir` 不允许出现）                                                           |
| `workdir`         | 新 job 的工作目录（可选，`type: acp` 与 `type: oir` 都可用）；相对路径相对调用方会话 cwd 解析且必须已存在；被 `peer_prompt` 的 `workdir` 参数覆盖，都不写时继承父会话 cwd；续跑忽略 |

## 信任与安全

- 项目层 `<cwd>/.oir/peers/*.md` 只允许 `type: oir`（纯 prompt）；`type: acp` 模板会执行外部命令并继承 daemon 环境，只允许放在用户层配置目录的 `peers/`，项目层出现会直接报 ERROR。项目层同名 `type: oir` 模板仍可覆盖全局模板。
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

## `type: oir`：另一个 oir session

在同一个 daemon 里按模板的 `model` / `effort` 新开一个普通 root oir session 当 peer：cwd 按 `workdir` 决定（调用参数 > 模板 `workdir` > 父会话），job id 就是 peer session id（`oir session list` 可见，数据库 `sessions.agent` 列记为 `peer:<模板名>`（标题 `peer <模板名>`），不会被 `oir -c` 选中，内部不声明 peer 工具），正文（角色 prompt）与首条 `task` 拼成单条 prompt（`role` + 空行 + `task`；正文为空时只发 `task`）作为第一轮 prompt 发送，之后只发 `task`。`model` 与 `effort` 可选（不写就用配置里的全局默认 `model` / `effort`）；`command` / `mode` / `env` 不允许出现，写了会判为解析错误。`oir peers` 列表里这类模板没有 cmd 段。

```markdown
---

type: oir
description: 同 daemon 的另一个模型（reviewer）
model: deepseek-flash
effort: high
---

你是一个 code reviewer。收到 task 后直接完成，最后交一份简短报告。
```
