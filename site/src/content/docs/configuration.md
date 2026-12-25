---

title: 配置指南
description: 配置目录、单文件 config.json、合并优先级、主要配置键与 --no-save 约束。
order: 11
section: config
---

# 配置指南

oir 按层加载单个 `config.json` 并合并，provider、model 与 MCP server 都声明在同一文件里；命令行 flag 见 [CLI 参考](/zh/docs/cli/)。

## 配置目录

配置目录解析顺序：`$OIR_CONFIG_DIR`（非空；设置但目录不存在时报错）→ `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir`。用户级配置 `config.json` 与事件库 `oir.db` 都以该目录为基准；三个变量都不可用时数据库退化为相对路径 `oir/oir.db`。

`config.json` 含凭据 (`api_key`)，建议设为仅本人可读 (`chmod 600`，代码不强制检查)。从旧位置的配置不自动迁移，请按 `config.json` 当前格式重新声明 provider、model 与 MCP 配置。

## 单文件配置

每层只有一个配置文件：

| #   | 文件                       | 说明                                                                                                  |
| --- | -------------------------- | ----------------------------------------------------------------------------------------------------- |
| 1   | `<config dir>/config.json` | 用户层配置 (trusted)；`providers`、`models` 与 `mcp` 键都在这里声明，`permissions` 规则也从这里加载。 |
| 2   | `<cwd>/.oir/config.json`   | 项目层配置 (untrusted)，可覆盖普通配置键；部分 trusted-only 键会被忽略。                              |

`mcp` 键的值就是 MCP server 列表 (顶层 `servers` 或 `mcpServers`)，见 [MCP](/zh/docs/mcp/)。

## JSON Schema

`config.json` 的 JSON Schema 托管在 <https://oir.qqntt.com/schema/config.schema.json>。在 `config.json` 顶层写 `"$schema"` 后，编辑器会按 draft 2020-12 为该文件提供补全与校验：

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "group/flash"
}
```

`$schema` 键本身会被 oir 忽略，不影响运行行为；schema 只描述 JSON 结构，model 与 provider 的对应关系、环境变量是否存在等仍在启动或请求时检查。

## 合并优先级

从低到高：

1. 默认值
2. 用户 `config.json`
3. 项目 `.oir/config.json`
4. CLI flags

`providers` 与 `models` 按 name/id 逐项合并：项目层同名条目覆盖用户层，其他条目保留。`mcp` 键按 user → project 顺序累加，`hooks` 同样跨层累加。模型、base URL 与权限模式没有环境变量覆盖入口，只从配置与 CLI flag 取得 (`-m` 改 `model` 选择，`--effort` / `--fast` 改对应配置)。`permissions` 规则只在用户层 trusted；项目层坏规则会中止启动。

## `config.json` 主要配置键

| 键                                                           | 默认 / 取值                                                                                                                                                                                                                             |
| ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `model`                                                      | 默认模型 id，必须是 `models` 里已配置的 id；`-m` 可覆盖选择。未配置任何模型且未设置 `model` / `-m` 时报错并列出已配置 id。                                                                                                              |
| `providers`                                                  | provider 声明表：`api` (四值，见 [模型与 Provider](/zh/docs/models/))、`base_url`、`api_key` 或 `api_key_env` 二选一。                                                                                                                  |
| `models`                                                     | 模型声明表：`provider` 必填且必须已定义；可选 `name` / `reasoning` / `efforts` / `fast` / `fast_tier` / `contextWindow` / `maxTokens` / `input` / `cost` / `thinkingLevelMap` / `compat` 能力，见 [模型与 Provider](/zh/docs/models/)。 |
| `mcp`                                                        | MCP server 列表 (顶层 `servers` 或 `mcpServers`)，跨层累加，见 [MCP](/zh/docs/mcp/)。                                                                                                                                                   |
| `permission_mode` (别名 `mode`)                              | `ask` (默认) / `auto` / `yolo` / `read-only`。                                                                                                                                                                                          |
| `session` / `continue_last`                                  | 会话 id 与继续最近会话开关 (对应 `-s` / `-c`)。                                                                                                                                                                                         |
| `max_steps` / `max_tokens`                                   | 每 Turn 步数上限 200；单次输出上限 0 表示回退模型 `maxTokens`（默认 16,384）。                                                                                                                                                          |
| `bash_timeout_ms`                                            | bash 默认超时，默认 120,000。                                                                                                                                                                                                           |
| `write_roots`                                                | 追加可写根目录 (写根默认 cwd)。                                                                                                                                                                                                         |
| `effort` / `fast` / `prompt_cache`                           | 推理强度 (默认 `high`)、fast 模式 (默认 `false`)、prompt 缓存 `5m` (默认) / `1h` / `off`。                                                                                                                                              |
| `subagents` / `subagent_max_parallel` / `subagent_max_depth` | `on` (默认) / `explicit` / `off`；并行 20；深度 1。                                                                                                                                                                                     |
| `hooks` / `skills`                                           | 生命周期 hook 与 skill 发现设置，见 [Hooks](/zh/docs/hooks/) 与 [commands 与 skills](/zh/docs/prompts/)。                                                                                                                               |
| `append_system_prompt` / `append_system_prompt_file`         | 追加到 **root 会话** system prompt 末尾（preamble + skills 之后）的文本，见下节；不透传 subagents。                                                                                                                                     |
| `permissions`                                                | `allow` / `ask` / `deny` 规则列表，见 [权限](/zh/docs/permissions/)。                                                                                                                                                                   |

- `db`、`budget_usd`、`auto_mode` 与 `compact_threshold` 已删除（`compact_threshold` 见 OIR-79：压缩阈值改由模型 `contextWindow` 与 `maxTokens` 推导），顶层 `base_url` 也已退休 (base URL 归 provider)：`config.json` 里出现任意一个都会直接报配置错误并点名该键。
- 未知键会被忽略；类型错误或非法取值 (如未知 `permission_mode`、未知 provider 的 `api`、模型指向未定义的 provider) 同样报配置错误并点名文件与键。
- `--no-save` 把事件库切到内存 `:memory:` (不落盘)，不能与 `-c/--continue` 或 `-s/--session` 同时使用。

## 追加 system prompt

harness 可以把一段固定文本追加到 **root 会话** system prompt 的末尾（preamble 与 skills 段之后），逐字追加、不改写 preamble 本身。两种写法二选一：

- `append_system_prompt`：内联字符串。
- `append_system_prompt_file`：文件路径；相对路径以 `config.json` 所在目录（配置目录）为基准，绝对路径原样使用。

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "append_system_prompt_file": "persona.md"
}
```

两个键同时出现在同一个 `config.json` 里、或文件读不到，都直接报配置错误并点名该键与文件；空字符串等同于未设置。**只接受用户层配置**：项目层（`<cwd>/.oir/config.json`，不受信）设置这两个键会报配置错误。

追加的文本**只进 root 会话**：`agent` 工具派生的子 agent 仍只拿到共享的 base system prompt（preamble + skills），不含这段追加，见 [子 agent](/zh/docs/subagents/)。

commands 与 skills 的目录搜索规则已移到 [commands 与 skills](/zh/docs/prompts/)；全部命令行 flag 见 [CLI 参考](/zh/docs/cli/)。
