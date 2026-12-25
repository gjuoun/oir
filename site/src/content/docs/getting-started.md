---

title: 快速开始
description: 用 curl 一键安装 oir，写好 config.json 配置模型，再运行第一个 headless prompt。
order: 1
section: start
---

# 快速开始

oir 是 oi 的 Rust 原生单二进制 coding agent：安装后得到一个可执行文件，配置、事件库与凭据都落在配置目录里。

## 安装

无需 Rust 工具链，一行 curl 安装：

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

默认安装到 `~/.local/bin/oir`；可用 `OIR_VERSION=0.0.1` 指定版本、`OIR_INSTALL_DIR=...` 覆盖安装目录。支持 macOS arm64 与 Linux x64/arm64；Intel Mac 不支持（无构建）。

安装后可运行 `oir --version` 确认版本，当前输出为 `oir 0.0.1`。

## 配置

配置目录默认是 `$HOME/.config/oir`，可用 `OIR_CONFIG_DIR` 覆盖；完整解析顺序与配置键见 [配置指南](/zh/docs/configuration/)。在其中的 `config.json` 里声明 provider、model 与凭据，`$schema` 行让编辑器校验与补全该文件：

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "group/flash",
  "providers": {
    "magpie": {
      "api": "openai-compatible",
      "base_url": "http://qinglong:3425/v1",
      "api_key_env": "MAGPIE_API_KEY"
    }
  },
  "models": {
    "group/flash": { "provider": "magpie", "reasoning": true }
  },
  "mcp": { "mcpServers": {} }
}
```

## 第一个 prompt

headless 模式用 `-p/--print` 传入 prompt：

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "总结这个仓库的布局"
```

默认权限模式是 `ask`：读操作自动允许，写文件和 shell 命令会被拒绝（headless 没有交互确认）。需要写文件或跑命令时加 `-y`（auto 模式）或 `--yolo`，或在配置的 `permissions.allow` 里放行：

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "把 TODO 整理成 notes.md" -y
```

模式与规则细节见 [权限](/zh/docs/permissions/)。

`--no-save` 使用内存事件库 `:memory:`，不落盘；它不能与 `-c/--continue` 或 `-s/--session` 同时使用：

```bash
OIR_CONFIG_DIR=/tmp/oir-smoke oir --no-save -p "只读检查 README.md"
```

## 下一步

配置项与命令行参数见 [配置](/zh/docs/configuration/)，工具面见 [工具](/zh/docs/tools/)。
