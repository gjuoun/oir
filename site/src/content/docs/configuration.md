---

title: 配置指南
description: config.json 的合并优先级、主要配置键与追加 system prompt。
order: 10
section: config
---

# 配置指南

oir 每层加载一个 `config.json` 并合并，provider、model 与 MCP server 都声明在同一文件里；配置目录位置、目录内容与 JSON Schema 见 [配置目录与 Schema](/zh/docs/config-location/)，命令行 flag 见 [CLI 参考](/zh/docs/cli/)。

## 合并优先级

从低到高：

1. 默认值
2. 用户层 `config.json`（trusted）
3. 项目层 `config.json`（untrusted）
4. CLI flags

- `providers` 与 `models` 按 name/id 逐项合并：项目层同名条目覆盖用户层，其他条目保留。
- `mcp` 键按用户层 → 项目层顺序累加。
- 模型与 base URL 没有环境变量覆盖入口，只从配置与 CLI flag 取得（`-m` 改 `model` 选择，`--effort` / `--fast` 改对应配置；`--output-format` 仅限 CLI，不是 `config.json` 键）。项目层不能设置 `append_system_prompt*`（见下文），两层位置与项目层文件见 [配置目录与 Schema](/zh/docs/config-location/)。

## `config.json` 主要配置键

`model` 键就是默认模型（未设置 `model` 或 `-m` 时不能跑 turn）；`effort` 键就是默认推理强度（`default: high`，`--effort` 可覆盖）。本表中的默认值统一以 `default:` 前缀标出。

| 键                                                   | 默认 / 取值                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `model`                                              | 默认模型 id（配置里的 `model` 键就是默认模型），必须是 `models` 里已配置的 id；`-m` 可覆盖选择。未设置 `model` / `-m` 时，运行会话报 `no model configured` 并列出已配置 id（若没有已配置模型也会说明）；未知模型报错并列出已配置 id。                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `providers`                                          | provider 声明表：`api` 必填，取四值之一（解析时去空白并转小写，见 [模型与 Provider](/zh/docs/models/)），`base_url` 必填且非空，`api_key` 或 `api_key_env` 二选一。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `models`                                             | 模型声明表：`provider` 必填，合并所有层后必须指向已定义的 provider；可选 `name` / `reasoning` / `efforts` / `fast` / `fast_tier` / `contextWindow` / `maxTokens` / `input` / `cost` / `thinkingLevelMap` / `compat`，见 [模型与 Provider](/zh/docs/models/)。                                                                                                                                                                                                                                                                                                                                                                                                      |
| `mcp`                                                | MCP server 列表（三种 transport：stdio / http / sse，对象顶层 `servers`，也接受 `mcpServers`；同时存在时 `servers` 优先），跨层累加，见 [MCP](/zh/docs/mcp/)。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `session` / `continue_last`                          | 会话 id 与继续最近会话开关（CLI 默认每次新建 session，`-c/--continue` 继续当前目录最近会话，`--session <id>` 指定/新建会话）；`--output-format` 非 text 仅限 `-p`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `max_tokens`                                         | 单次输出上限，`default: 0` 表示回退模型 `maxTokens`（模型未设置时 `default: 16384`）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `effort` / `fast`                                    | `effort` 是默认推理强度（非空字符串，`default: high`；`--effort` 可覆盖）；`fast` 取 bool 或 `on` / `true` / `off` / `false`（`default: false`）。提示缓存保留没有配置键：运行时可用环境变量 `PI_CACHE_RETENTION=long` 选择长保留，未设置时为 short（见 [模型与 Provider](/zh/docs/models/)）。                                                                                                                                                                                                                                                                                                                                                                    |
| `subagents` / `subagent_max_parallel`                | `subagents` 取 `on`（`default: on`）/ `explicit`（大小写敏感），也接受布尔 `true`=`on`；`false` 或 `"off"` 报配置错误（`subagents cannot be disabled: remove all agent templates to hide the agent tools`）；`explicit` 不加硬限制，但会在 `agent_prompt` 描述末尾追加仅在用户明确要求时使用的提示；`subagent_max_parallel` `default: 20`（≥1）；subagent 不可嵌套：子 session 不声明 `agent_*` / `peer_*` 工具（OIR-175 规则 14），`subagent_max_depth` 配置键已删除，出现即报配置错误；没有内置模板：模板全部来自用户文件（见 [配置目录与 Schema](/zh/docs/config-location/) 与 [子 Agent](/zh/docs/subagents/)）；没有任何模板文件时三个 `agent_*` 工具不声明。 |
| `peer_max_parallel`                                  | 同时运行的 peer job 数上限，`default: 10`（≥1），与 `subagent_max_parallel` 相互独立；达到上限时新开或续跑的 `peer_prompt` 立即报错、不排队；peer 模板与工具见 [Peer 同事](/zh/docs/peers/)。                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `media_read`                                         | per-kind 专用模型 map：只接受 `image` kind（其他 kind 报配置错误），值是非空模型 id；`media_read` 看图时用该模型发一次新的模型请求，模型必须存在于 `models`（否则会话启动时报错并点名 `media_read.image`）；未配置时用会话模型，模型 `input` 不含 image 时工具报错。                                                                                                                                                                                                                                                                                                                                                                                               |
| `append_system_prompt` / `append_system_prompt_file` | 插入 **root 会话** system prompt 的 `&lt;codemode&gt;` 段之后（`&lt;project_context&gt;` 与 `&lt;cwd&gt;` 之前）的文本，见下节；不透传 subagents。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |

- `db`、`budget_usd`、`auto_mode`、`compact_threshold`、`bash_timeout_ms`、`max_steps`、`prompt_cache`、顶层 `base_url` 与 `permission_mode` / `mode` / `permissions` / `write_roots` / `skills` 已删除；出现任意一个都会直接报配置错误并点名该键（`compact_threshold` 改由模型 `contextWindow` 与生效输出上限推导，`bash_timeout_ms` 改为 blocking bash 固定 30 s、已知长命令 5 s 探针，`max_steps` 改为 Turn 步数不设上限，`prompt_cache` 的迁移方法是删除该键：长保留改用运行时环境变量 `PI_CACHE_RETENTION=long`，`prompt_cache_key` 改用模型级 `compat.promptCacheKeyMode`；没有保留配置键，retention 是运行时解析）。其中 `skills` 与 commands（自定义 slash commands）一样是故意不做，不是以后会加回来：oir 围绕轻量与 print mode 设计，不需要它们。
- 未知顶层键会被忽略，`providers` / `models` / `compat` 等对象里的未知键也忽略；`media_read` kind 这类封闭映射里的未知键会报配置错误。类型错误或非法取值（例如未知 provider 的 `api`、模型指向未定义的 provider）同样报配置错误并点名文件与键。
- `--no-save` CLI flag 已移除。
- 旧的 `type: oir` peer 模板已删除：模板文件会报错并提示迁移，改用 `agents/*.md` 的 subagent 模板（见 [Peer 模板](/zh/docs/peer-templates/)）。

## 子 Agent 模板字段

模板是一个带 frontmatter 的 markdown 文件，放在 `<配置目录>/agents/*.md` 或 `<cwd>/.oir/agents/*.md`（同名时项目覆盖全局）。文件名去掉 `.md` 即 preset 名，正文作为子 agent 的 system prompt。

- `description`（必填）：一行简介，列在 `agent_prompt` 的可用 preset 列表里。
- `model`（可选）：覆盖模型 id，默认继承父会话模型。
- `effort`（可选）：覆盖推理强度，默认继承父 turn。
- `context`（可选）：`fresh` 或 `fork`，默认 `fresh`。
- `tools`（可选）：内层工具白名单（`[read, bash]` 流程列表或逗号分隔的工具名，支持内建工具与 `mcp__*`）；省略时允许全部工具。
- 未知键会被忽略。

新起 job 必须带 `preset`；续跑已结束的 job 时可以省略。模板的使用方式见 [子 Agent](/zh/docs/subagents/)。

## Peer 模板解析规则

Peer 模板的 frontmatter 是严格解析的。下列任一情况都会让该模板文件解析失败：该 peer 被排除出工具面，`oir peers` 列出 `<name> ERROR <message>`（退出码仍为 0），`peer_prompt` 点名它时报解析错误，其它模板与会话不受影响。

- 必须以 `---` 开头、以 `---` 闭合；正文作为角色 prompt。
- 未知 key（包括拼写错误）、无法识别的 `type`、缺少必填的 `description`。
- 非空且无冒号的行、重复的 key。
- `env` 必须写成 flow map（`env: {KEY: "value"}` 或 `env: {}`），key 可加引号（如 `{"FOO": "bar"}`）；空值或空白值、重复 key、空 key、逗号空洞、块式写法都会报错。
- `command` 必须是 flow list，且第一个元素（程序名）非空；双引号字符串支持 `\"` 转义，允许 `""` 作为空 argv 元素；未加引号的值含 `[ ] { }`、引号后缺逗号都会报错。
- 模板文件必须是普通文件（解析 symlink 后）且不超过 1 MiB；同一目录下仅大小写不同的同名文件（如 `foo.md` 与 `foo.MD`）会全部报错并都不可用。
- `workdir` 不是模板字段，它是 `peer_prompt` 的调用参数；模板 frontmatter 里写 `workdir:` 会报未知 key。
- 旧的 `type: oir` 模板文件已删除：会报错并提示迁移，改用 `agents/*.md` 的 subagent 模板。

完整字段与示例见 [Peer 模板](/zh/docs/peer-templates/)。

## 配置值解析

凡是按字符串解析的配置值（顶层 `model` / `session` / `effort`，provider 的 `base_url` 与 `api_key`，以及 MCP server 的 `command`、`url`、`args` 与 `env` / `headers` 的值）都按同一种三段规则在配置加载时解析：

- **字面字符串**：普通字符串原样使用。
- **`${NAME}` 插值**：字符串里可以嵌入变量引用（可出现多次，也可嵌在文本中间），加载时替换为同名环境变量的值。变量名须是 `[A-Za-z_][A-Za-z0-9_]*`；`${` 未闭合、变量名非法或变量未设置都报配置错误并点名配置键。
- **`!command`**：值以 `!` 开头时，其余部分是 shell 命令（Unix 上用 `sh -c`，Windows 上用 `cmd /C`），加载时执行，取 stdout 并去掉首尾空白，超时 10 秒；命令为空、启动失败、退出非零或超时都报配置错误。

值都必须是字符串：把值写成对象（旧的环境变量引用对象）不再接受，报配置错误并提示改用字符串 `"${VAR}"`、`"!command"` 或字面字符串。

## mcp 键的 transport 规则

`mcp` 键的值是 JSON 对象，顶层为 `servers`（也接受 `mcpServers`；同时存在时 `servers` 优先）。server 名只能使用 `[A-Za-z0-9-]`。`type` 字段选择 transport（也接受别名 `transport`）：

- `stdio`：本地子进程。`command` 必填，`args` 为字符串数组（默认空），`env` 为对象，其值是字符串并按上节三段规则解析（字面量、变量插值或 `!command`；缺少变量或命令失败时报错；键名不能为空且不能含 `=` 或 NUL）。省略 `type` 但带 `command` 时推断为 stdio。
- `http`：streamable HTTP（也接受 `streamable-http`、`streamableHttp`；省略 `type` 时的默认）。`url` 必填，`headers` 同下。
- `sse`：legacy HTTP+SSE。`url` 与 `headers` 的规则与 http 相同。

通用规则：

- `url` 必须是 http(s) URL；明文 `http://` 允许用于任何 host。
- 同一 server 不能同时给 `url` 和 `command`。未知 `type`、stdio 缺 `command`、http/sse 缺 `url`、非法的 `args`/`env` 类型都报配置错误。`headers` 只适用于 http/sse，`args`/`env` 只适用于 stdio。
- `headers` 的值必须是字符串，按上节三段规则解析（字面量、变量插值或 `!command`）；对象值一律报错。

示例与工具命名见 [MCP](/zh/docs/mcp/)。

## 追加 system prompt

harness 可以把一段固定文本插入 **root 会话** system prompt 的 `&lt;codemode&gt;` 段之后（`&lt;project_context&gt;` 与 `&lt;cwd&gt;` 之前），逐字追加、不改写 preamble 本身。两种写法二选一：

- `append_system_prompt`：内联字符串。
- `append_system_prompt_file`：文件路径；相对路径以该 `config.json` 所在目录为基准，绝对路径原样使用。

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "append_system_prompt_file": "persona.md"
}
```

两个键同时出现在同一个 `config.json` 里、`append_system_prompt_file` 为空路径、或文件读不到，都直接报配置错误并点名该键与文件；`append_system_prompt` 为空字符串、或文件内容为空时等同于未设置。**只接受用户层配置**（trusted）：项目层（untrusted）设置这两个键会报配置错误。

追加的文本**只进 root 会话**：`agent_prompt` 派生的子 agent 仍只拿到共享的 base system prompt（preamble）、`<active_agent name="…"/>`、模板正文、`<codemode>` 以及继承的 `<project_context>` 与 `<cwd>`，不含这段追加，见 [子 Agent](/zh/docs/subagents/)。

全部命令行 flag 见 [CLI 参考](/zh/docs/cli/)。
