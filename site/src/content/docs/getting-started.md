---

title: 快速开始
description: 用 curl 一键安装 oir，写好 config.json 配置模型，再运行第一个 headless prompt。
order: 1
section: start
---

# 快速开始

oir 是 oi 的 Rust 原生单二进制 coding agent：安装后得到一个可执行文件，配置、事件库与凭据都在配置目录里（位置见 [配置目录与 Schema](/zh/docs/config-location/)）。

## 安装

无需 Rust 工具链，一行 curl 安装：

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

默认安装到 `~/.local/bin/oir`；可用 `OIR_VERSION=0.0.2` 指定版本、`OIR_INSTALL_DIR=...` 覆盖安装目录、`OIR_RELEASES_URL=...` 覆盖发布源（默认 `https://github.com/gjuoun/oir/releases`）。支持 macOS arm64 与 Linux x64；Intel Mac 与 Linux arm64 不提供构建。Windows x64 不走这个 POSIX 脚本：直接从 [GitHub Releases](https://github.com/gjuoun/oir/releases) 下载 `oir-windows-x64.exe` 放进 PATH（daemon 在 Windows 上用命名管道通信、不生成 socket 文件；shell 工具需要 PATH 里有 `sh`，如 Git Bash 或 MSYS2）。

安装后可运行 `oir --version` 确认版本，当前输出为 `oir 0.0.2`。

## 配置

在 `config.json` 里声明 provider、model 与凭据；配置目录位置、目录内容与 JSON Schema 说明见 [配置目录与 Schema](/zh/docs/config-location/)。用 `$schema` 关联 schema 可获得编辑器补全与校验：

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "gpt-5",
  "providers": {
    "openai": {
      "api": "openai-compatible",
      "base_url": "https://api.openai.com/v1",
      "api_key_env": "OPENAI_API_KEY"
    }
  },
  "models": {
    "gpt-5": { "provider": "openai", "reasoning": true }
  },
  "mcp": { "mcpServers": {} }
}
```

首次运行、还没有任何 provider/model 配置时，跑带 prompt 的命令不会自动进入交互，而是报错并指引你先配置——两种路径任选：给「人」用的是交互式 `oir setup`（在终端里一步步选 API 类型、填 base_url、API key 或环境变量名、model id，写入配置目录的 `config.json`，文件权限 0600）；给 agent 与脚本用的是非交互的 `oir init`，它只把带占位符的模板写到同一路径并打印路径，你再按[配置文档](/zh/docs/configuration/)把 API key 和 model 填好。已有任何 provider 或 model 配置时，这两个命令都不会覆盖现有配置。

## 第一个 prompt

headless 模式把 prompt 作为位置参数传入：

```bash
oir "总结这个仓库的布局"
```

工具调用没有权限 gate（OIR-90 删除了 permission 系统）：写文件和 shell 命令直接执行。示例：

```bash
oir "把 TODO 整理成 notes.md"
```

会话生命周期与控制用子命令：`oir session new [PROMPT]`、`oir session continue [<id>] [PROMPT]`、`oir session list`、`oir session show <id>`、`oir session steer|queue|stop <id> ...`。

## 故意不做的：skills 与 commands

oir 故意不做 skills（`SKILL.md` 发现与 system prompt 注入）和 commands（自定义 slash commands）。因为 oir 是 headless agent，不需要它们；这不是缺功能，也不是待办，没有相关的配置键和子命令。

## 下一步

配置目录与 Schema 见 [配置目录与 Schema](/zh/docs/config-location/)，配置键与命令行参数见 [配置](/zh/docs/configuration/)，工具面见 [工具](/zh/docs/tools/)。
