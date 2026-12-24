---

title: 快速开始
description: 用 curl 一键安装 oir，解析配置目录，并运行第一个 headless prompt。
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

## 第一个 prompt

headless 模式用 `-p/--print` 传入 prompt：

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "总结这个仓库的布局"
```

`--no-save` 使用内存事件库 `:memory:`，不落盘；它不能与 `-c/--continue` 或 `-s/--session` 同时使用：

```bash
OIR_CONFIG_DIR=/tmp/oir-smoke oir --no-save -p "只读检查 README.md"
```

## 配置目录

配置目录按以下顺序解析：

1. `$OIR_CONFIG_DIR`（非空即用；已设置但目录不存在时报错）
2. `$XDG_CONFIG_HOME/oir`
3. `$HOME/.config/oir`

`config.json`、`projects.json`、`mcp.json` 与事件库 `oir.db` 都以该目录为基准；三个变量都不可用时数据库退化为相对路径 `oir/oir.db`。

## 下一步

配置项与命令行参数见 [配置](/zh/docs/configuration/)，工具面见 [工具](/zh/docs/tools/)。
