# oir

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

oir 是 oi 的 Rust 原生单二进制 coding agent（Rust-native coding agent runtime）。

## 工具面

- **内建文件与 shell**：`read`（读取文本/列出目录，支持 offset/limit）、`write`、`edit`（精确替换，默认要求唯一匹配）、`bash`（同步执行或 `background: true`）、`process`（后台任务 `list` / `status` / `kill`）。
- **codemode**：在 rquickjs 沙箱内运行 async JavaScript，脚本内通过 `tools.<name>` 逐个调用工具，每次内层调用单独过权限 gate；默认堆 64 MiB、墙钟 60 s。
- **agent**：子 agent 工具；内置唯一 `worker` 类型（继承父 agent 的工具与权限，max_steps 50，默认 fresh，不派生子 agent），支持 fresh/fork 上下文、background 与 worktree 隔离，受 `subagent_max_parallel`（默认 6）和 `subagent_max_depth`（默认 1）限制。
- **MCP**：服务器工具以 `mcp__<server>__<tool>` 暴露，另有 `list_mcp_resources` / `read_mcp_resource` 访问 resources；连接成功后在启动时固定工具 catalog 快照。

## 配置面

配置目录按 `$OIR_CONFIG_DIR` → `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir` 解析，`oir.db` 也位于该目录。共 2 层配置文件：

1. `<config dir>/config.json` — 用户配置（trusted）。
2. `<cwd>/.oir/config.json` — 项目配置（untrusted）。

provider、model 与 MCP server 都声明在同一个 `config.json` 里：`providers.<name>` 写 `api`（`openai-compatible` / `anthropic` / `responses` / `gemini`）、`base_url` 与 `api_key` 或 `api_key_env`；`models.<id>` 写 `provider` 与可选 caps（`reasoning` / `efforts` / `fast` / `fast_tier`）；`mcp` 键就是 MCP server 列表。模型解析不再按 id 前缀猜 wire。

合并优先级为默认值 → 用户配置 → 项目配置 → CLI flags（`providers` / `models` 按 key 逐项合并，`mcp` 与 `hooks` 累加）；模型、base URL 与权限模式没有环境变量覆盖入口。`--no-save` 使用内存库 `:memory:`，不能与 `-c` 或 `-s` 同时使用。

- **commands 目录**：`<config dir>/commands` 与 `<cwd>/.oir/commands`；`review.md` 对应 `/review`，子目录 `git/commit.md` 对应 `/git:commit`。
- **skills 目录**：`~/.agents/skills`、`<config dir>/skills`、`<cwd>/.agents/skills`、`<cwd>/.oir/skills`，以及 `skills.roots` 追加目录；每个 skill 是含 `SKILL.md` 的目录，同名后者覆盖前者。

## Layout

```text
crates/oir/src/client/   CLI 入口、参数解析、prompt/附件与 Turn 输出
crates/oir/src/kernel/   配置、store、Turn、模型、工具分发、gate、hooks、MCP、codemode、子 agent
crates/oir/src/tools/    内建 read/write/edit/bash 与后台 process 工具
docs/                    架构与特性文档
scripts/check.sh         统一本地门禁
```

## 文档

- `docs/architecture.md` — 当前三层模块图、Turn 状态机、持久层、模型层、配置面、codemode/compact 与 lints。
- `docs/features/map.ts` — 特性地图（domain-ts 源；`bun run features` 按需渲染到 stdout）。

## 本地门禁

在仓库根运行单一门禁脚本，默认跑全部 6 个 stage：

```bash
bash scripts/check.sh            # 全部：fmt clippy test check lines300 boundary
bash scripts/check.sh clippy     # 只跑指定 stage（可传多个）
```

- **fmt** — `cargo fmt --check`（配置见 `rustfmt.toml`）
- **clippy** — `cargo clippy -p oir --all-targets -- -D warnings`（workspace lints 见根 `Cargo.toml`）
- **test** — `cargo test -p oir`
- **check** — `cargo check --workspace`
- **lines300** — `crates` 下每个 `.rs` 文件（含测试）不超过 300 行
- **boundary** — `crates/oir/src/kernel` 与 `crates/oir/src/tools` 不得引用 `crate::client`

每个 stage 打印 `ok <stage>` 或 `FAIL <stage>`；全部通过打印 `gate ok`（exit 0），否则打印 `gate FAILED`（exit 1）。未知 stage 名也会使门禁失败。

## 网站

`site/` 是 oir 的成品文档站：Astro 7 + Tailwind v4 静态站点，Bigface Light 纸质风格、极简排版，模板拷自 bigface-theme。文档分 4 章 13 页：开始（快速开始）/ 运行时（架构、会话与事件存储、模型与 Provider）/ 能力（内建工具、codemode、子 agent、MCP、commands 与 skills、Hooks）/ 配置与权限（配置指南、权限、CLI 参考），侧栏按章分组。

本地运行：

```bash
cd site && bun install
bun run dev      # 本地开发服务器
bun run build    # 静态输出到 site/dist/
bun run preview  # 预览 dist/
```

站点自带门禁：`bun run typecheck`（`astro check`）、`bun run lint`（biome）与 `bun run build`。

## License

[MITNC-1.0](LICENSE) (MIT + NO CLAUDE) © 2026 Jun Guo
