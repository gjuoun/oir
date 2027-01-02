# oir-219 总入口：oir vs PI 性能对照（最终态）

Date (UTC): 2027-01-02. Host: baihu (Linux x86_64, 36 cores, shared 10-user host).
Runtime: node v24.24.0, bun 1.3.14, rustc 1.100.0 (`1.100.0-x86_64-unknown-linux-gnu`).
oir `oir 0.0.16`（`Cargo.toml` 版本**未 bump**，仍 `0.0.16`）；PI main 口径 **1.6.0**（与 Jun Mac 一致），secondary 口径 **1.12.0**。

> 本页是 oir-219 的**总入口**。首屏给出最终 oir vs PI 对照表（表行逐字复用 `docs/design/oir-219/final-comparison.md` §2）与逐场景胜负判定；证据、发现过程、macOS 归因、复现细节全部按文件路径引用，不在此重复。

## 1. 首屏：最终对照表 — oir vs PI 1.6.0, TURN_N=9（n=9，正式收敛口径）

Harness: `docs/design/oir-219/bench/compare.ts`（同进程 / 同 mock SSE provider / ABBA 交替顺序；每 binary×scenario 1 次 excluded warm-up + `TURN_N=9` timed reps；请求数断言 text=1 / tool=3 / long_history=1）。Run window: `2027-01-02T07:40:25Z`–`2027-01-02T07:42:36Z`。**表行与 `docs/design/oir-219/final-comparison.md` §2 逐格一致（逐字复制）**：

| scenario | oir median (ms) | PI 1.6.0 median (ms) | 比值 ratio (oir/PI) | 每次 runs (n=9 / TURN_N=9, ms) | 判定 + 差距数值 |
|---|---|---|---|---|---|
| text | 25.21 | 649.78 | 0.039 | oir: 69.85, 26.14, 91.12, 21.43, 23.91, 40.22, 25.21, 23.66, 24.58 · PI: 651.39, 678.43, 648.15, 644.07, 637.12, 642.55, 699.10, 650.27, 649.78 | **超越** · oir 快 25.8×（差距 -624.57 ms） |
| tool | 26.95 | 666.51 | 0.040 | oir: 4447.95, 24.97, 21.85, 3424.74, 28.55, 26.95, 25.78, 33.64, 25.79 · PI: 658.62, 668.55, 662.48, 664.92, 669.46, 666.51, 701.85, 683.22, 660.76 | **超越** · oir 快 24.7×（差距 -639.56 ms） |
| long_history | 7.16 | 656.14 | 0.011 | oir: 10.31, 6.18, 11.28, 7.16, 6.19, 6.44, 11.85, 5.61, 7.85 · PI: 667.46, 641.35, 643.46, 633.61, 665.82, 656.14, 676.03, 626.03, 670.03 | **超越** · oir 快 91.6×（差距 -648.98 ms） |

### 逐场景胜负判定

- `text`：**超越** — oir 25.21 ms vs PI 649.78 ms（ratio 0.039，快 25.8×，差距 -624.57 ms）。
- `tool`：**超越** — oir 26.95 ms vs PI 666.51 ms（ratio 0.040，快 24.7×，差距 -639.56 ms）。
- `long_history`：**超越** — oir 7.16 ms vs PI 656.14 ms（ratio 0.011，快 91.6×，差距 -648.98 ms）。

判定口径：判定词基于同场 ABBA median 对比（oir median ≤ PI median 且差距远超单次抖动区间则记 **超越**；区间重叠且无显著差距记 **追平**；仍显著慢于 PI 记 **仍落后**；协议不可比记 **不可比**且不计胜负）。三场景 oir 均 **超越**，没有 **追平** / **仍落后** / **不可比** 场景。

口径注（**不在本页重新判胜负**）：
- 跨实现绝对毫秒**不可比**（两边运行时、协议 body、daemon 口径不等价），判定只用同场 ABBA median 比值与差距；完整口径差表见 `docs/design/oir-219/final-comparison.md` §5 与 `docs/design/oir-219/pi-discovery.md` §6（另见 `docs/design/oir-219/baseline.md` 协议等价性表注）。
- **warm daemon 口径差**：oir 的 `long_history` timed 第 16 turn 走 warm daemon（spawn→首请求 2.21 ms），PI 无 daemon、每个 turn 都是冷 node 进程 + 读盘加载 session；因此 `long_history` 的 91.6× 不能读成「模型/会话更快」的纯收益。
- **PI 三个版本对照**：PI 1.12.0 同法（TURN_N=9）仍三场景 **超越**（22.8× / 12.3× / 93.6×），说明 1.6.0 主表不是旧版本偏置；见 `docs/design/oir-219/final-comparison.md` §3。
- **与早期 baseline 的关系（无矛盾）**：`docs/design/oir-219/baseline.md` 与 `docs/design/oir-219/pi-baseline.md` 记录的是更早的 TURN_N=5 基线（不同时间窗与负载；oir 官方那次 text 23.29 / tool 29.86 / long_history 7.48 ms，PI 单边 text 657.01 / tool 708.32 / long_history 634.37 ms），与本页 TURN_N=9 正式收敛口径数字不同但判定一致（三场景 oir 胜）。
- 绝对 ms 会随共享宿主机 load 漂移，只有同窗配对比值稳健。

## 2. 文档索引（按文件路径）

| 文件路径 | 内容 |
|---|---|
| `docs/design/oir-219/pi-discovery.md` | PI 未预装证据、非全局 `npm pack` 安装口径、版本/体积表、node ≥ 22.19 必须（bun 崩）、`models.json` schema、适配点 A1..A10、三场景协议等价性 / 口径差表 |
| `docs/design/oir-219/pi-baseline.md` | PI 单边基线：1.6.0（main 口径）与 1.12.0（secondary 口径），TURN_N=5 原始输出 + 表 |
| `docs/design/oir-219/baseline.md` | 双边基线：oir TURN_N=5 官方那次（含 raw output）、版本/体积对照、冷启动粗分段表、协议等价性 / 口径差表注、第二次同场噪声对照 |
| `docs/design/oir-219/final-comparison.md` | 最终收敛对照（TURN_N=9）：fresh binary 身份/新鲜度、PI 1.6.0 主表 + raw output、PI 1.12.0 第二表 + raw output、分段表（证据等级定义）、口径差表注、候选点 / 自我否定、复现命令 |
| `docs/design/oir-219/cold-path-macos.md` | v0.0.15 -> v0.0.16 macOS 冷路径回归归因：Linux 佐证（分段计时 + ptrace syscall 计数 + 片段）、证据等级、8 个可疑项、可修项 D1（t04 修复 R1-R4 清单与单测）、产品取舍 D2、**待 Mac 复测**清单与命令 |
| `docs/design/oir-219/bench/README.md` | `bench/pi-turn.ts` 适配器说明：env（`PI_BIN` / `TURN_N` / `TURN_TIMEOUT_MS`）、三场景、mock SSE wire、portability（`bench/*.ts` 无宿主绝对路径） |
| `docs/design/oir-219/acceptance.md` | 本轮 oir-219 的验收记录路径（由验收 leg t08 落盘；本入口只引用路径，最终验收结论以该文件为准） |

## 3. PI 版本 / 安装口径

- **PI 未预装**：baihu 上 `command -v pi` 为空、`~/.pi` 不存在（证据见 `docs/design/oir-219/pi-discovery.md` §1）。
- **非全局安装**（`npm pack` + 解包，不需 `node_modules`，包是自包含 bundle）：两版本并排解包到 `$HOME/.oir/relay/oir/deps/pi-<ver>`：

```bash
mkdir -p /tmp/oir219-pack && cd /tmp/oir219-pack
npm pack @earendil-works/pi-coding-agent@1.6.0    # main 口径（与 Jun Mac 一致）
npm pack @earendil-works/pi-coding-agent@1.12.0   # secondary 口径
for v in 1.6.0 1.12.0; do
  mkdir -p "$HOME/.oir/relay/oir/deps/pi-$v"
  tar xzf "earendil-works-pi-coding-agent-$v.tgz" -C "$HOME/.oir/relay/oir/deps/pi-$v"
done
```

- **入口**：`.../pi-<ver>/package/dist/bundle/cli.js`（160 字节 shim，加载 `dist/bundle/chunks/`）。
- **运行时**：必须 node ≥ 22.19（实测 v24.24.0）；bun 运行 PI bundle 会崩（`webidl.util.markAsUncloneable is not a function`）。bench 在 `PI_BIN` 以 `.js` 结尾时自动用 `node <PI_BIN>` 起进程。
- **bench 实际调用**：`node cli.js -p "<prompt>" --model mock/m --no-session`（`long_history` 用 `--session-id turnbench`）；默认 text 输出模式（**不传** `--mode`），离线用 env `PI_OFFLINE=1`（等价 `--offline`）；provider 由每 rep 写入的 `<HOME>/.pi/agent/models.json` 配置（schema 见 `pi-discovery.md` §4）。
- **版本号**：oir `0.0.16`（本轮未 bump）；PI 1.6.0 / 1.12.0 均为上游未改版本。

## 4. 复现命令

完整原文（含 PATH、build flags、freshness 检查）见 `docs/design/oir-219/final-comparison.md` §7 与 `docs/design/oir-219/baseline.md` "Build" 节；核心命令：

```bash
cd <workspace root>
export PATH="<rust toolchain 1.100.0>/bin:$HOME/.cargo/bin:$PATH"

# 1) fresh release build（freshness: binary mtime > newest source mtime）
CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t06 \
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
B=/tmp/oir-219-target-oir-219-t06/release/oir
sha256sum "$B"; stat -c '%s %y' "$B"; "$B" --version

# 2) 正式收敛对照：oir vs PI 1.6.0，TURN_N=9（同窗 ABBA）
OIR_BIN="$B" PI_BIN="$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js" \
  TURN_N=9 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/compare.ts

# 3) 最新版对照：oir vs PI 1.12.0，TURN_N=9
OIR_BIN="$B" PI_BIN="$HOME/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js" \
  TURN_N=9 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/compare.ts

# 4) PI 单边基线（TURN_N=5，对应 pi-baseline.md）
PI_BIN="$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js" \
  TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/pi-turn.ts

# 5) 仓库 gate
bash scripts/check.sh guardrail features fmt lines300 boundary
```

说明：`bench/compare.ts` 与 `bench/pi-turn.ts` 在本轮之前已有独立基线；本页所有数字以 `final-comparison.md` 的 TURN_N=9 两表为准。

## 5. 待 Mac 复测命令（macOS 结论全部 **待 Mac 复测**）

`docs/design/oir-219/cold-path-macos.md` 的 Linux 毫秒/ syscall 计数**不是 macOS 结论**。macOS 侧假设、证据等级与完整命令见其 §d D3、§5 与 §6.5；最短路径：

```bash
# macOS 上 v0.0.15 vs v0.0.16 release 二进制 A/B（同机、交替、记录 Mac 型号/macOS/APFS/负载）
OIR_BIN=/path/to/oir-0.0.15-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
OIR_BIN=/path/to/oir-0.0.16-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
# 判据：同窗口相对 A/B（new_best <= ref_best*1.5 + 3.0 ms），不用 Linux 绝对毫秒替代
```

其余待 Mac 项：`fs_usage` / `dtruss` 采样 materialize 的 fsync + 父目录 fsync + hard_link（可疑项 1/2/4）、`otool -L` / `dyld_info -bind` 查系统 libsqlite3 首次绑定（可疑项 3）、canonicalize（R2）在 `/var` → `/private/var` 上的 readlink 次数、`project_context` 在真实 git 仓内的 canonicalize 占比、以及 D2 四项产品取舍（仍 escalate 给 lead）。

## 6. 一致性核对

- 版本号：`Cargo.toml` 仍 `version = "0.0.16"`，本轮文档整合未 bump；`oir --version` 输出 `oir 0.0.16`。
- 本页首屏表与 `docs/design/oir-219/final-comparison.md` §2 三行逐格一致（数字、runs、判定、差距）；与 `docs/design/oir-219/baseline.md` / `docs/design/oir-219/pi-baseline.md` 的 TURN_N=5 基线判定同向、无矛盾（差异来自轮次/负载/协议版本，已在 §1 口径注说明）。
- `docs/design/oir-219/bench/*.ts` 无宿主绝对路径（PI 由 `PI_BIN` 或 `$HOME` 解析，临时树用 `mkdtemp`，mock server 只绑 `127.0.0.1`）。
- SDK 文档与代码一致：`packages/sdk/README.md`（`events.subscribe({ signal?: AbortSignal })`、取消贯穿 parser 加载 / fetch / 错误体读取 / `reader.read()`、55 个单测 + 7 个契约用例）与 `docs/sdk-size.md` 的 OIR-219 节（TS-only，CLI binary 增量 0 B）。