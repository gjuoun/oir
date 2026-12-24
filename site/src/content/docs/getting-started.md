---

title: 快速开始
description: 用 curl 一键安装 oir（或从源码构建）、解析配置目录、运行 headless prompt 与本地门禁。
order: 1
section: start
---

# 快速开始

oir 是 oi 的 Rust 原生单二进制 coding agent：编译产出一个可执行文件，配置、事件库与凭据都落在配置目录里。

## 安装

无需 Rust 工具链，一行 curl 安装：

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

默认安装到 `~/.local/bin/oir`；可用 `OIR_VERSION=0.0.1` 指定版本、`OIR_INSTALL_DIR=...` 覆盖安装目录。支持 macOS arm64 与 Linux x64/arm64；Intel Mac 不支持（无构建）。

## 从源码构建

工具链由 `rust-toolchain.toml` 固定（含 clippy / rustfmt 组件）。在仓库根运行 `cargo build --release` 构建 release 单二进制：

```bash
cargo build --release
```

产物是 strip 后的单二进制 `target/release/oir`（约 4.6 MB）；`cargo run -p oir -- --version` 打印 `oir 0.0.1`。

## 配置目录

配置目录按以下顺序解析：

1. `$OIR_CONFIG_DIR`（非空即用；已设置但目录不存在时报错）
2. `$XDG_CONFIG_HOME/oir`
3. `$HOME/.config/oir`

`config.json`、`projects.json`、`mcp.json` 与事件库 `oir.db` 都以该目录为基准；三个变量都不可用时数据库退化为相对路径 `oir/oir.db`。

## 运行

headless 模式用 `-p/--print` 传入 prompt：

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "总结这个仓库的布局"
```

`--no-save` 使用内存事件库 `:memory:`，不落盘；它不能与 `-c/--continue` 或 `-s/--session` 同时使用：

```bash
OIR_CONFIG_DIR=/tmp/oir-smoke oir --no-save -p "只读检查 README.md"
```

配置项与命令行参数见 [配置](/docs/configuration/)，工具面见 [工具](/docs/tools/)。

## 本地门禁

在仓库根运行 `bash scripts/check.sh` 统一门禁脚本（默认按顺序跑 fmt → clippy → test → check → features → lines300 → boundary）：

```bash
bash scripts/check.sh           # 全部 stage
bash scripts/check.sh test      # 只跑指定 stage（可传多个）
```

每个 stage 打印 `ok <stage>` 或 `FAIL <stage>`；全部通过打印 `gate ok`（exit 0），否则打印 `gate FAILED`（exit 1）。
