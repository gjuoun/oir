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

首次运行、还没有任何 provider/model 配置时，跑带 prompt 的命令不会自动进入交互，而是报错并指引你先配置——两种路径任选：给「人」用的是可反复运行的交互式 `oir setup`：每次在终端里选 API 类型、provider 名字（与已有同名时提示改名或输入 `overwrite` 确认覆盖）、`base_url`、API key 或环境变量名，然后自动拉取该 provider 的模型列表并让你至少选一个（输入序号如 `1,3,5`；拉取失败或列表为空时退化为手动输入逗号分隔的 model id），把 provider 与选中的 model 追加写进配置目录的 `config.json`（0600），保留已有的其它 provider、model 与配置键；给 agent 与脚本用的是非交互的 `oir init`，它只把带占位符的模板写到同一路径并打印路径，已有 provider 或 model 配置时不覆盖，你再按[配置文档](/zh/docs/configuration/)把 API key 和 model 填好。

## 第一个 prompt

`oir` 默认进入交互模式：带 prompt 时先跑这个 prompt 再进入循环（`› ` 提示符、同一 session、`exit` / Ctrl-D 退出）；prompt 作为位置参数传入，一次性运行用 `-p`：

```bash
oir -p "总结这个仓库的布局"
```

工具调用没有权限 gate（OIR-90 删除了 permission 系统）：写文件和 shell 命令直接执行。示例：

```bash
oir -p "把 TODO 整理成 notes.md"
```

默认每次运行都新建一个 session；想接着上次的会话继续，用 `-c` / `--continue`（继续当前目录最近的 session），或用 `--session <id>` 指定会话（存在就续用，不存在就用该 id 新建，不带 id 则新建）：

```bash
cd ~/code/a && oir "看看这里"          # 默认交互：先跑这个 prompt，再进循环（新 session）
cd ~/code/a && oir -c                 # 继续该目录最近的 session，进循环
cd ~/code/b && oir -p -c "继续刚才的"  # 一次性：跑一个 turn 后退出
cd ~/code/a && oir --session my-work   # 打开（或新建）id 为 my-work 的 session
```

- `-p` / `--print`：一次性模式，跑一个 turn 后退出（脚本/agent 用这个），例如 `oir -p "总结这个仓库的布局"`。
- `-c` / `--continue`：继续当前目录最近的 session（没有就新建）。
- `-s` / `--session [<id>]`：带 id 时续用该 session（不存在就用该 id 新建），不带 id 时新建 session。
- `--work-dir <path>`：指定本次运行的 cwd（session cwd 与 prompt/tool cwd 都用它；目录不存在或不是目录会报错）。
- 默认交互模式（无 `-p`）：`› ` 提示符循环、同一 session、`exit` / Ctrl-D 退出、多行输入（Ctrl+J / Shift+Enter）、Ctrl-C 取消 turn 或按两次退出、工具调用以整行宽灰底块显示（`✓ <tool> <参数>`，失败 `✗`），例如直接运行 `oir`。
- `--model` / `--effort` 等 flag 在两种模式下都照常生效。
- 会话控制子命令：`oir session list`、`oir session show <id>`、`oir session steer|queue|stop <id> ...`。

## 故意不做的：skills 与 commands

oir 故意不做 skills（`SKILL.md` 发现与 system prompt 注入）和 commands（自定义 slash commands）。因为 oir 是 headless agent，不需要它们；这不是缺功能，也不是待办，没有相关的配置键和子命令。

## 下一步

配置目录与 Schema 见 [配置目录与 Schema](/zh/docs/config-location/)，配置键与命令行参数见 [配置](/zh/docs/configuration/)，工具面见 [工具](/zh/docs/tools/)。
