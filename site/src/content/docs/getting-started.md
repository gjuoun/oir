---

title: 快速开始
description: 轻量 Rust 单二进制安装、配置 model 与 provider，并运行第一个 print mode prompt。
order: 1
section: start
---

# 快速开始

oir 是一个轻量、为 print mode 而生的 Rust 单二进制 coding agent：无运行时依赖，空闲 RSS 约 2 MB，启动即跑。安装后只得到一个可执行文件，配置、事件库与凭据都在配置目录里（位置见 [配置目录与 Schema](/zh/docs/config-location/)）。

## 安装

无需 Rust 工具链，一行 curl 安装：

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

默认安装到 `~/.local/bin/oir`；可用 `OIR_VERSION=0.0.7` 指定版本、`OIR_INSTALL_DIR=...` 覆盖安装目录、`OIR_RELEASES_URL=...` 覆盖发布源（默认 `https://github.com/gjuoun/oir/releases`）。支持 macOS arm64 与 Linux x64；Intel Mac 与 Linux arm64 不提供构建。Windows x64 不走这个 POSIX 脚本：直接从 [GitHub Releases](https://github.com/gjuoun/oir/releases) 下载 `oir-windows-x64.exe` 放进 PATH（daemon 在 Windows 上用命名管道通信、不生成 socket 文件；shell 工具需要 PATH 里有 `sh`，如 Git Bash 或 MSYS2）。

| 平台        | v0.0.7 体积（约） |
| ----------- | ----------------- |
| macOS arm64 | 2.9 MB            |
| Linux x64   | 4.2 MB            |
| Windows x64 | 3.8 MB            |

安装后运行 `oir --version` 确认版本，当前输出为 `oir 0.0.7`。安装脚本成功后还会打印下一步提示：先跑 `oir setup` 新增 provider 与模型（交互式引导），或先跑 `oir init` 写一份带占位符的模板配置。

卸载：`curl -fsSL https://oir.qqntt.com/install.sh | sh -s -- --uninstall` 会先尝试停掉 daemon 再删除 `~/.local/bin/oir`（可用 `OIR_INSTALL_DIR` 指定其他目录），配置与会话数据仍保留在 `~/.config/oir`，需要的话自行删除。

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

首次运行、还没有任何 provider/model 配置时，跑带 prompt 的命令不会自动进入交互引导，而是报错并指引你先配置。两种路径任选：

- **给人用 — `oir setup`**：可反复运行的交互式引导，在终端里依次选 API 类型、provider 名字（与已有同名时提示改名或输入 `overwrite` 确认覆盖）、`base_url`、API key 或环境变量名，再自动拉取模型列表并让你至少选一个（如 `1,3,5`；拉取失败或列表为空时退化为手动输入逗号分隔的 model id）。选中的 provider 与 model 会合并写进配置目录的 `config.json`（0600），保留已有配置。
- **给脚本与 agent 用 — `oir init`**：非交互地把带占位符的模板写到同一路径并打印路径，已有 provider 或 model 配置时不覆盖；之后按 [配置指南](/zh/docs/configuration/) 填好 API key 和 model。

## 第一个 prompt（print mode）

oir 的核心用法是 print mode（`-p` / `--print`）：跑一个 turn，按 `--output-format` 输出结果并退出，适合脚本、CI、管道与上层 agent 调用：

```bash
oir -p "总结这个仓库的布局"
```

结构化输出、从文件或 stdin 读取 prompt 同样是一条命令：

```bash
oir -p --output-format json "检查当前目录并给出摘要"
echo "把 TODO 整理成 notes.md" | oir -p --prompt-file -
```

工具调用没有权限 gate：写文件和 shell 命令直接执行。

默认每次运行都新建一个 session；想接着上次的会话继续，用 `-c` / `--continue`（继续当前目录最近的 session），或用 `--session <id>` 指定会话（存在就续用，不存在就用该 id 新建，不带 id 则新建）：

```bash
cd ~/code/a && oir -p "看看这里"                # 一次性（print mode）：新 session，跑完即退出
cd ~/code/b && oir -p -c "继续刚才的"           # 一次性：继续该目录最近的 session
cd ~/code/a && oir -p --session my-work "继续"  # 一次性：打开（或新建）id 为 my-work 的 session
```

常用参数与子命令：

- `-p` / `--print`：一次性模式，跑一个 turn 后退出（核心用法；必须带 prompt 或 `--prompt-file`）。
- `--output-format <text|json|stream-json>`：默认 `text`；`json` 与 `stream-json` 仅在 `-p` 下可用。
- `--prompt-file <path>`：从文件读取 prompt（`-` 读 stdin，上限 16 MiB）。
- `-c` / `--continue`：继续当前目录最近的 session（没有就新建）。
- `-s` / `--session [<id>]`：带 id 时续用或新建该 session，不带 id 时新建 session。
- `--work-dir <path>`：指定本次运行的 cwd（session cwd 与 prompt/tool cwd 都用它；目录不存在或不是目录会报错）。
- `--model` / `--effort` / `--fast`：按次覆盖模型、推理强度与 fast 模式。
- 会话控制子命令：`oir session list`、`oir session show <id>`、`oir session steer|queue|stop <id> ...`。

### 交互模式

交互模式仍然保留：不传 `-p` 时默认进入终端循环（`› ` 提示符、同一 session、`exit` / Ctrl-D 退出、Ctrl+J / Shift+Enter 多行输入、Ctrl-C 取消 turn 或按两次退出、工具调用以整行宽灰底块显示 `✓ <tool> <参数>` / 失败 `✗`）。传入位置 prompt 会先跑该 prompt 再进入循环。细节见 [CLI 参考](/zh/docs/cli/)。

## 故意不做的：skills 与 commands

oir 故意不做 skills（`SKILL.md` 发现与 system prompt 注入）和 commands（自定义 slash commands）。oir 围绕轻量与 print mode 设计，不需要它们；这不是缺功能，也不是待办，没有相关的配置键和子命令。

## 下一步

- 全部 flags、输出格式与退出码见 [CLI 参考](/zh/docs/cli/)
- 工具面与后台任务见 [内建工具](/zh/docs/tools/) 与 [codemode 沙箱](/zh/docs/codemode/)
- 并行子 agent 编排见 [子 Agent](/zh/docs/subagents/)
- 把外部 coding-agent harness（`type: acp`）当主 Agent 跑在 oir 里见 [Host 模式](/zh/docs/host/)
- 配置目录、Schema 与配置键见 [配置目录与 Schema](/zh/docs/config-location/) 与 [配置指南](/zh/docs/configuration/)
- 把外部 coding-agent harness（`type: acp`）或同 daemon 的另一个 oir session（`type: oir`）当同事调用见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)
- 计划中方向见 [路线图](/zh/docs/roadmap/)
