# 测试机（e2e 统一入口）

`scripts/e2e.sh` 是仓库常驻的统一 e2e 入口：一次调用串起快速 gate、完整 gate、SDK 合约、
panel 浏览器 e2e、turn bench 与并发压力 rig。每个 stage 在独立的临时 HOME 下运行，stdout+stderr
汇入各自的日志文件；单个 stage 失败不会中断后续 stage。

## 用法

```bash
bash scripts/e2e.sh --list                     # 打印 stage 列表
bash scripts/e2e.sh --help                     # 用法
bash scripts/e2e.sh                            # 默认 all = gate sdk-contract panel-e2e bench
bash scripts/e2e.sh --stage quick
bash scripts/e2e.sh --stage quick --stage sdk-contract
OIR_E2E_LOG_DIR=/tmp/oir-e2e bash scripts/e2e.sh --stage gate
```

输出契约：每个 stage 打印 `ok <stage>`（成功）或 `FAIL <stage>` + 该 stage 日志最后 30 行 +
日志路径；所有请求的 stage 跑完后打印 `E2E_ALL_OK`（全部通过，exit 0）或 `E2E_FAILED`
（exit 1）。未知 stage 立即 `FAIL <stage> (unknown stage; see --list)` 并 exit 1。

## stage 表与覆盖范围

| stage | 实际执行 | 覆盖内容 | 预计时长 |
|---|---|---|---|
| `quick` | `bash scripts/check.sh fmt test lines300 boundary guardrail` | 格式、`cargo test --workspace`（全部 Rust 集成/e2e 目标：`daemon_e2e`、`config_bind_e2e`、`interactive_e2e`、`nonblocking_e2e`、`global_session`、`onboarding`、`session_control_e2e` + lib unit）、300 行上限、层边界、guardrail | 约 2–6 分钟（warm `CARGO_TARGET_DIR` 缓存；首次冷构建另加 10 分钟以上） |
| `gate` | `bash scripts/check.sh`（无参 = 全部 10 个默认 stage） | `fmt clippy test lite features guardrail lint lines300 boundary panel`（`unit`、`panel-e2e`、`ui` 为 opt-in）；`features`/`lint` 需要 `node_modules`（缺失时 check.sh 自带 `bun install` 提示），`panel` 需要 `nsh` | 约 8–20 分钟（视编译缓存） |
| `sdk-contract` | 确保 debug 二进制（`OIR_BIN` 优先；否则 `${CARGO_TARGET_DIR:-$PWD/target}/debug/oir`；不存在则 `cargo build -p oir`）后 `bun test packages/sdk-contract/test/contract.test.ts` | 真 daemon 的 `@oir/sdk` 合约（health/version/list/events/subscribe/jobs） | 约 30–90 秒（需临时构建 debug 二进制时另加 1–5 分钟） |
| `panel-e2e` | `cd apps/panel && bun run e2e:web` | 真 daemon + headless Chrome CDP 驱动嵌入 panel（手填 URL+token、列表、详情、SSE 实时推送） | 约 1–3 分钟 |
| `bench` | `OIR_BIN` 已设则直接用；否则按 canonical release 构建（见下）后 `TURN_N=${TURN_N:-5} bun docs/design/code-slim-199/bench/turn.ts` | `text`/`tool`/`long_history` 三场景 turn 计时（release 二进制口径） | 约 10–25 分钟（含 release 构建）；`OIR_BIN` 已给出时约 10–60 秒 |
| `stress` | `bun scripts/e2e-stress.ts`（透传 `OIR_BIN`、`STRESS_N`、`STRESS_SUBSCRIBERS`、`STRESS_IDLE_MS`、`STRESS_GLOBAL_TIMEOUT_MS`；`scripts/e2e-stress.ts` 缺失时该 stage 明确 FAIL 并打印缺失原因） | 并发 one-shot turn + 多路 SDK 全局订阅/断线 resume/每订阅 resume 后至少 1 个新事件/无缺口/峰值 RSS/无僵尸 daemon；启动进度行记录 `idle_ms=`/`global_timeout_ms=`，结束记录 `min_post_resume_events=`；全部断言通过才打印唯一 `STRESS_OK`；cleanup 先 await 子进程退出再对账僵尸 daemon | 约 1–2 分钟（默认 `STRESS_N=8` / `STRESS_SUBSCRIBERS=4`，受 turn 耗时影响；整轮由 `STRESS_GLOBAL_TIMEOUT_MS` 默认 240000 兜底） |

bench 的 canonical release 构建（`OIR_BIN` 未设时由 `scripts/e2e.sh` 自动执行）：

```bash
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
```

构建产物落在 `${CARGO_TARGET_DIR:-$PWD/target}/release/oir`，并作为 `OIR_BIN` 传给 bench。

## 依赖

- **bun**：workspace 安装/脚本与测试运行器（`bun test`、`bun run e2e:web`、bench、stress；`packageManager` 钉在 `bun@1.3.14`）。`gate` 的 `features`/`lint` 需要仓库根 `node_modules`（`bun install`）。
- **node**：site/panel 工具链（mise 安装的 node 24；`bun` 与 `node` 必须能在 `PATH` 里找到）。`scripts/e2e.sh` 在切临时 HOME **之前**按调用方 HOME 解析真实工具二进制：`~/.local/share/mise/installs` 下的 `node/*/bin`、`bun/*/bin`、`go/*/bin`、`ripgrep/*/.mise-bins` 与 `ripgrep-*/rg` 所在目录、`fd/*/.mise-bins`，再补 `~/.local/bin` 与 `~/.cargo/bin`（cargo 仍由活动 rustup 工具链 bin 前置），并把 `~/.local/share/mise/shims` 从继承的 `PATH` 中剔除、只追加在最末尾作为最后兜底。原因：临时 HOME 下 mise shim 会报 `mise ERROR ... config not trusted` 并退出非 0，`rg`/`node`/`bun` 不可用会让 gate 的 `feature-gate`（rg 扫描为空）与 `turbo lint` 假红。
- **Chrome/Chromium**：仅 `panel-e2e` 需要。`scripts/e2e.sh` 在切临时 HOME **之前**就用调用方 HOME（`$CALLER_HOME`）探测 Chrome，并把命中的第一个可执行文件导出为 `OIR_E2E_CHROME`（启动时打印 `chrome: <路径>`），所以 stage 内的空临时 HOME 不会让 `homedir()` 找不到浏览器；调用方自己设的 `OIR_E2E_CHROME` 原样保留。探测顺序：`$OIR_E2E_CHROME` → Linux `~/.cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell`、`chromium-*/chrome-linux64/chrome`、`chromium-*/chrome-linux/chrome`（兜底）→ macOS `~/Library/Caches/ms-playwright`（`chrome-headless-shell-mac-arm64` / `chrome-headless-shell-mac-x64`、`chrome-mac/Chromium.app`）→ `/Applications/Google Chrome.app`。
- **Rust toolchain（rustup）**：`rust-toolchain.toml` 钉 `1.100.0`（含 clippy / rustfmt / rust-src）。`Cargo.toml` 声明了 unstable 的 `panic-immediate-abort` profile key，所以所有 stage 默认 `RUSTC_BOOTSTRAP=1`；bench 的 `-Zbuild-std=std,panic_abort` 需要 `rust-src` 组件。
- **宿主 cargo 注意**：本机 `$HOME/.cargo/bin/cargo` 可能被替换成忽略 `CARGO_TARGET_DIR` 的 fork。`scripts/e2e.sh` 在切临时 HOME 之前用 `rustup show active-toolchain` 解析活动工具链并把 `$RUSTUP_HOME/toolchains/<tc>/bin` 前置到 `PATH`（找不到 rustup 才退回 `PATH` / `$HOME/.cargo/bin`）。

## 负载纪律（串行）

- 重命令一律串行：不要在跑 `gate`/`cargo test`/`bench` 的同时并发跑另一份 cargo 或 bench；`scripts/e2e.sh` 本身按顺序逐个 stage 执行。
- 跑前先看负载：`uptime`（load average）与 `free -g`。**load 持续 > 80 就停下来等降温**再继续，并把等待写进记录。
- 建议用保守的 `CARGO_BUILD_JOBS=6` 做节流（宿主核数远多于 6，6 只是留出余量的保守值，不是机器核数），避免 cargo 占满整机并行度影响同机其它任务；`RUST_TEST_THREADS` 可同步收敛。
- 压力 rig（`stress`）和 bench 不与 gate 并行；长跑（`TURN_N=21`）单独占窗口。

## 临时 HOME 隔离

- 每个 stage 先按调用方 `HOME` 解析并导出 `CARGO_HOME`、`RUSTUP_HOME`、`MISE_STATE_DIR` 与 `PATH`（真实工具二进制前置，mise shims 仅末尾兜底，见「依赖」），然后再 `mktemp -d` 出全新的临时 HOME，`unset OIR_CONFIG_DIR XDG_CONFIG_HOME`，以该 HOME 运行 stage，结束即删除（EXIT trap 兜底清理）。
- `scripts/e2e.sh` 的 EXIT trap 无论 stage 成功还是失败都会清理本次在仓库内生成的构建/缓存目录：根 `.turbo`、`packages/*/.turbo`、`apps/panel/.turbo`、`apps/panel/.nsh`（`nsh package` 输出）、`apps/site/.turbo`、`apps/site/.astro`、`apps/site/dist`，所以跑完 gate 后工作树不留生成物（node_modules 与 target 另由调用方/verify 管理）。
- 调用方 env 原样透传（不用 `env -i`）：`OIR_BIN`、`CARGO_TARGET_DIR`、`CARGO_BUILD_JOBS`、`RUSTC_BOOTSTRAP`、`TURN_N`、`STRESS_N`、`STRESS_SUBSCRIBERS`、`STRESS_IDLE_MS`、`STRESS_GLOBAL_TIMEOUT_MS`、`OIR_E2E_CHROME`、`OIR_E2E_LOG_DIR`。
- 宿主真实的 HOME 配置目录永不被读写；`apps/panel/e2e-web.mjs` 与 `scripts/check.sh` 的 `test`/`unit`/`panel` 也各自在临时 HOME 下运行。
- Chrome 自动发现同样发生在切 HOME 之前：`scripts/e2e.sh` 在 stage 开始前按调用方 HOME 解析 `OIR_E2E_CHROME` 并导出，`apps/panel/e2e-web.mjs` 的 `chromeCandidates()` 在 stage 内即使因临时 `homedir()` 找不到缓存，也会用显式的 `OIR_E2E_CHROME`；只有调用方显式指定 `OIR_E2E_CHROME` 时才不自动探测。

## 日志与保留

- 日志目录：`OIR_E2E_LOG_DIR`（未设时用 `mktemp -d` 建目录），脚本开头打印 `log dir: <路径>`。
- 每个 stage 写 `<log dir>/<stage>.log`（stdout+stderr 合并）；成功与失败都保留，失败时额外打印该日志最后 30 行与日志路径。
- 建议每次高强度执行（如 gate 连跑 3 遍、stress、long-stability）用独立 `OIR_E2E_LOG_DIR` 并把日志原样归档保留；不要覆盖历史日志。

## 环境变量

| 变量 | 作用 | 默认 |
|---|---|---|
| `OIR_BIN` | 指定已构建的 `oir` 二进制（`sdk-contract`/`bench`/`stress` 优先使用；`bench` 设了就跳过 release 构建） | 未设：debug 二进制（`sdk-contract`）或 release 二进制（`bench`） |
| `CARGO_TARGET_DIR` | cargo 目标目录（共享 warm 缓存） | `$PWD/target` |
| `CARGO_BUILD_JOBS` | 并行编译任务数（负载纪律） | cargo 默认 |
| `RUSTC_BOOTSTRAP` | 启用 unstable `panic-immediate-abort` profile key | `1` |
| `TURN_N` | bench 每场景轮数 | `5` |
| `STRESS_N` | 并发 one-shot turn 数 | `8` |
| `STRESS_SUBSCRIBERS` | 并发 SDK 订阅路数 | `4` |
| `STRESS_IDLE_MS` | stress 每路订阅等待事件的空闲判定窗口（毫秒） | `3000` |
| `STRESS_GLOBAL_TIMEOUT_MS` | stress 整轮运行的全局超时上限（毫秒） | `240000` |
| `OIR_E2E_CHROME` | 指定 Chrome/Chromium 可执行文件（设了就不自动探测） | 切临时 HOME 前按调用方 HOME 自动探测（Linux `~/.cache/ms-playwright`、macOS `~/Library/Caches/ms-playwright`、`/Applications/Google Chrome.app`）并导出 |
| `OIR_E2E_LOG_DIR` | stage 日志目录 | `mktemp -d` 临时目录 |

## 相关文档

- `AGENTS.md`（Commands：`bash scripts/check.sh` 的 gate stage 说明）
- `scripts/check.sh`（gate 各 stage 的权威定义）
- `docs/design/code-slim-199/bench/README.md`（bench 口径）
- `docs/guardrails.md`（guardrail 规则与缺口）