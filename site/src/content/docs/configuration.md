---

title: 配置指南
description: 配置目录、6 个配置文件、合并优先级、环境变量、config.json 主要配置键与 --no-save 约束。
order: 11
section: config
---

# 配置指南

oir 按层加载配置并合并，凭据有单独的回退路径；命令行 flag 见 [CLI 参考](/zh/docs/cli/)。

## 配置目录

配置目录解析顺序：`$OIR_CONFIG_DIR`（非空；设置但目录不存在时报错）→ `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir`。`config.json`、`projects.json`、`mcp.json` 与事件库 `oir.db` 都以该目录为基准；三个变量都不可用时数据库退化为相对路径 `oir/oir.db`。

## 6 个配置文件

| #   | 文件                         | 说明                                                                                                                                                              |
| --- | ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | `<config dir>/config.json`   | 用户层配置（trusted）；权限 `permissions` 规则也从这里加载。                                                                                                      |
| 2   | `<cwd>/.oir/config.json`     | 项目层配置（untrusted），可覆盖普通配置键；部分 trusted-only 键会被忽略。                                                                                         |
| 3   | `<config dir>/projects.json` | 以 cwd 字符串为 key 的项目配置条目（trusted 层）。                                                                                                                |
| 4   | `<config dir>/mcp.json`      | 用户 MCP server 配置，见 [MCP](/zh/docs/mcp/)。                                                                                                                   |
| 5   | `<cwd>/.oir/mcp.json`        | 项目 MCP server 配置，追加在用户 MCP 配置之后。                                                                                                                   |
| 6   | `secrets.json` 回退          | 0600 凭据文件；路径为 `$OIR_CONFIG_DIR/secrets.json`，否则 `$XDG_DATA_HOME/oir/secrets.json`，否则 `$HOME/.local/share/oir/secrets.json`；macOS 会先查 keychain。 |

## 合并优先级

从低到高：

1. 默认值
2. 用户 `config.json`
3. 项目 `.oir/config.json`
4. `projects.json` 对应的项目条目
5. 环境变量
6. CLI flags

环境变量支持 `OIR_MODEL`、`OIR_BASE_URL`、`OIR_PERMISSION_MODE`（非空才生效）。`permissions` 规则只在 user / projects 层 trusted；项目层坏规则会中止启动。

## `config.json` 主要配置键

| 键                                                           | 默认 / 取值                                                                                               |
| ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------- |
| `model` / `base_url`                                         | 模型 id 与自定义 base URL；`OIR_MODEL`、`-m` 可覆盖。                                                     |
| `permission_mode`（别名 `mode`）                             | `ask`（默认）/ `auto` / `yolo` / `read-only`；环境变量 `OIR_PERMISSION_MODE`。                            |
| `session` / `continue_last`                                  | 会话 id 与继续最近会话开关（对应 `-s` / `-c`）。                                                          |
| `max_steps` / `max_tokens`                                   | 每 Turn 步数上限 200；单次输出上限 0 表示回退 64,000。                                                    |
| `compact_threshold`                                          | 压缩阈值，默认 400,000 tokens。                                                                           |
| `bash_timeout_ms`                                            | bash 默认超时，默认 120,000。                                                                             |
| `write_roots`                                                | 追加可写根目录（写根默认 cwd）。                                                                          |
| `effort` / `fast` / `prompt_cache`                           | 推理强度（默认 `high`）、fast 模式（默认 `false`）、prompt 缓存 `5m`（默认）/ `1h` / `off`。              |
| `providers`                                                  | 已解析，但消费端尚未接线。                                                                                |
| `subagents` / `subagent_max_parallel` / `subagent_max_depth` | `on`（默认）/ `explicit` / `off`；并行 6；深度 1。                                                        |
| `hooks` / `skills`                                           | 生命周期 hook 与 skill 发现设置，见 [Hooks](/zh/docs/hooks/) 与 [commands 与 skills](/zh/docs/prompts/)。 |
| `permissions`                                                | `allow` / `ask` / `deny` 规则列表，见 [权限](/zh/docs/permissions/)。                                     |

- `db`（OIR-30）、`budget_usd` 与 `auto_mode`（OIR-46）三个键已删除：`config.json` 里出现任意一个都会直接报配置错误并点名该键。
- 未知键会被忽略；类型错误或非法取值（如未知 `permission_mode`）同样报配置错误。
- `--no-save` 把事件库切到内存 `:memory:`（不落盘），不能与 `-c/--continue` 或 `-s/--session` 同时使用。

commands 与 skills 的目录搜索规则已移到 [commands 与 skills](/zh/docs/prompts/)；全部命令行 flag 见 [CLI 参考](/zh/docs/cli/)。
