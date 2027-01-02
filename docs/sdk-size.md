# SDK 体积与 CLI release binary 体积记账（OIR-216 t05）

**结论：SDK 独立编译，不打包进 CLI（`cargo tree -p oir` 无 `oir-sdk`，release 构建日志 0 条 `oir-sdk`）；CLI release binary 从 main 基线 3437896 B 到 pre-merge dev head（t11 树）3602440 B，增量 164544 B（+4.79%），归因 t01 axum 地基 164352 B + t08 CORS/HEAD 加固 192 B，远低于 4707436 B 门限（余量 1104996 B）。**

**合并后口径（merged head = `oir-216-dev` 12a89ae9 = OIR-216 全部工作 + main 的 codemode 提交 32346205）：发布的 head binary 为 3606312 B，对同一 main 基线 3437896 B 的增量 168416 B（+4.90%）= OIR-216 自身 164544 B（归因不变：axum 164352 + t08 192）+ main codemode 提交 32346205 带来的 3872 B；门限 4707436 B 余量 1101124 B，增量门限 168416 <= 400000 通过。t11 的 3602440 / 164544 是 pre-merge dev head 数，保留在下文并已标注 pre-merge。**

## 0. 口径（Linux x86_64，离线）

- 工具链：`rustc 1.100.0 (0ef1bc386 2026-11-09)` / `cargo 1.100.0 (3acc79c0c 2026-11-05)`，`rustup` 已装 `rust-src` + `wasm32-unknown-unknown`，`-Zbuild-std` 可用（因此不需要 plain `cargo build --release -p oir` 回退口径）。
- CLI 构建环境变量（三个点同一口径）：

```bash
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none"
export CARGO_TARGET_DIR=/tmp/oir-216-target-$(basename "$PWD")
export CARGO_NET_OFFLINE=true
cargo build --release -p oir -Zbuild-std=std,panic_abort
```

- 构建后取数：`stat -c %s "$CARGO_TARGET_DIR/release/oir"`、`sha256sum "$CARGO_TARGET_DIR/release/oir"`。
- release profile（`Cargo.toml`）：`opt-level = "z"`、`lto = "fat"`、`codegen-units = 1`、`panic = "immediate-abort"`、`strip = true`。

## (a) 独立性证明：SDK 不编译进 CLI

工作区两个 member（`Cargo.toml`）：`members = ["apps/oir", "crates/oir-sdk"]`；`apps/oir/Cargo.toml` 的 `[dependencies]` 没有任何 `oir-sdk` 条目。

```bash
# 1) 依赖树里没有 oir-sdk（exit 0 的构建环境下）
cargo tree -p oir | grep -c oir-sdk     # -> 0
cargo tree -p oir | wc -l              # -> 225 行（顶层是 oir v0.0.16，直接依赖里是 axum v0.8.9 / tokio / serde / ...）
cargo tree -p oir | head -3
# oir v0.0.16 (.../apps/oir)
# ├── axum v0.8.9
# │   ├── axum-core v0.5.6

# 2) clean release 构建从不编译 oir-sdk
rm -rf "$CARGO_TARGET_DIR"
cargo build --release -p oir -Zbuild-std=std,panic_abort > build.log 2>&1
grep -c '^   Compiling' build.log       # -> 115
grep -c 'Compiling oir-sdk' build.log   # -> 0
grep -n 'oir-sdk' build.log             # -> 无输出（0 行命中）
tail -2 build.log
#    Compiling tokio-rustls v0.26.6
#     Finished `release` profile [optimized] target(s) in 1m 28s
```

> 证据出处（OIR-216 t11 复验）：上面这组 clean build 命令由 t11 在最终树（含 README 编辑）上现场重跑一遍并保留日志 `/tmp/oir-216-t11-clean.log`（一次性产物、不随仓库提交；命令与这里逐字相同，环境变量同 §0）：`grep -c '^   Compiling'` = **115**、`Compiling oir-sdk` = **0**、`grep -c 'oir-sdk'` = **0**、cargo 报 `Finished release profile [optimized] target(s) in 1m 29s`（墙钟 89s）、产物 **3602440** B、sha256 `0014b48de93d75646ae1da53fdc33d1761a268efdac9f403d47c1afa9059c596`。t05 原文的 1m28s / 88s 与 t10 记录的 115 单元 / 1m31s / 92s 是同一条命令的另两次 clean 构建耗时（t05/t10 只把结果写进其 step1 evidence，日志未留存；t10 曾引用的 `/tmp/oir-216-t10-clean.log` 是一次性临时产物，现已不存在），耗时差 1–3s 属机器负载噪声；日志尾部两行的顺序取决于 cargo 并行调度，不是固定值。
>
> 最终严格集成验证日志（现存）：`/tmp/oir-216-try-t10-r1-verify.log` —— `gate ok`、`44 pass`（@oir/sdk）、`5 pass`（@oir/sdk-contract）、release 构建段 `Compiling oir-sdk` 命中 **0**、`grep -c 'oir-sdk'` = **0**、`release_bytes=3602440 delta=164544`。该日志是增量（非 clean）release 构建，不能替代 clean 单元数证据；clean 的 115 个编译单元 / 1m29s 以 t11 的 `/tmp/oir-216-t11-clean.log` 为准。

SDK 只在 wasm 路径单独编译：`cd packages/sdk && bun run build:wasm` → `cargo build -p oir-sdk --target wasm32-unknown-unknown --profile wasm-release`（t05 记录 6.65s、12 个编译单元；t10 现场重跑 `CARGO_TARGET_DIR=/tmp/oir-216-t10-wasm CARGO_NET_OFFLINE=true bun run build:wasm` = 6.69s、12 行 `Compiling`（`proc-macro2 / unicode-ident / quote / serde_core / zmij / serde / serde_json / memchr / itoa / syn / serde_derive / oir-sdk`），与 `-p oir` 的 115 个单元无交集）。

## (b) WASM 产物（packages/sdk/wasm/oir_sdk_core.wasm）

| 产物 | raw bytes | `gzip -9 -c` bytes | sha256 |
|---|---|---|---|
| `packages/sdk/wasm/oir_sdk_core.wasm` | 149987 | 66338 | `079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3` |

```bash
stat -c %s packages/sdk/wasm/oir_sdk_core.wasm          # 149987
sha256sum packages/sdk/wasm/oir_sdk_core.wasm           # 079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3
gzip -9 -c packages/sdk/wasm/oir_sdk_core.wasm | wc -c  # 66338
```

**重建复现检查**：`cd packages/sdk && CARGO_TARGET_DIR=/tmp/oir-216-wasm-target bun run build:wasm`（离线）产出 `149987` bytes、sha256 `079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3`，与仓库内已提交产物**逐字节一致**（`cmp` 通过；临时 target 目录用后已删除，仓库内产物未改动）。t10 现场重跑同一检查（`CARGO_TARGET_DIR=/tmp/oir-216-t10-wasm`，先备份再 `cmp`，不一致则回滚）：6.69s、12 个编译单元、`cmp` 通过、产物仍为 149987 B 且 sha256 不变，临时 target 与备份已删除；t11 复验再次重跑同一检查并保留日志 `/tmp/oir-216-t11-wasm.log`（`CARGO_TARGET_DIR=/tmp/oir-216-t11-wasm-target`，先备份再 `cmp`）：6.97s、12 行 `Compiling`、`cmp=identical`、产物 149987 B 且 sha256 仍为 `079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3`，临时 target 与备份已删除（t10 的 wasm 重跑日志未单独留存，属一次性现场测量）。

## (c) TS 包体积（排除 node_modules）

| 包 | 文件数 | 原始文件字节和 | `tar.gz`（gzip -9）bytes | 逐文件 `gzip -9` 之和 |
|---|---|---|---|---|
| `packages/sdk` | 19 | 247802 | 94119 | 98716 |
| `packages/sdk-example` | 4 | 4492 | 1980 | 2008 |
| `packages/sdk-contract` | 5 | 24335 | 6609 | 6965 |

> 上表为 **OIR-219 t05 最终树实测**（取代 OIR-216 t11 的旧值：packages/sdk 18/230445/89940/94227，packages/sdk-contract 5/19207/5683/5844）；OIR-219 SDK legs 是 TS-only 变更，详见文末「OIR-219 t05」章节。

```bash
for p in sdk sdk-example sdk-contract; do
  echo "files $p = $(find packages/$p -type f -not -path '*/node_modules/*' | wc -l)"
  echo "raw_sum $p = $(find packages/$p -type f -not -path '*/node_modules/*' -printf '%s\n' | awk '{s+=$1} END{print s}')"
  echo "tar_gz_9 $p = $(tar --exclude=node_modules -cf - -C packages $p | gzip -9 -c | wc -c)"
  echo "per_file_gz_9 $p = $(find packages/$p -type f -not -path '*/node_modules/*' -print0 | xargs -0 -I{} sh -c 'gzip -9 -c "{}" | wc -c' | awk '{s+=$1} END{print s}')"
done
```

说明：`packages/sdk` 的 230445 B 里有 149987 B 是 wasm 产物本身，TS 源码/配置/测试/README 合计 80458 B；`sdk-example`、`sdk-contract` 是两个消费者包（各自 `"@oir/sdk": "workspace:*"`），只算自己目录的文件，不含 SDK 本体。

> 重测口径（OIR-216 t11，最终树）：`packages/sdk/README.md` 的体积章节改为只链接本文件、不再重复 TS 包字节数（README 从 25203 B 变为 25226 B，+23 B）后，按上面同一组命令重测：`packages/sdk` = 18 文件 230445 raw / 89940 tar.gz-9 / 94227 逐文件 gzip（t10 表的 230422 / 89935 / 94218 是 README 编辑前的旧值）；`sdk-example` = 4 文件 4492 / 1980 / 2008（t10 表的 1971 / 1191 / 1219 已过期，以本表为准）；`sdk-contract` = 5 文件 19207 / 5683 / 5844（未变）。本表数字只在最终树实测一次：`docs/sdk-size.md` 与 `docs/features/areas/api.ts` 在 `packages/sdk` 之外，编辑它们不会改变这些数字；任何对 `packages/sdk` 的再次编辑（含 README）都会使 `packages/sdk` 行失效，需重测。表中 `tar.gz` 列是 `tar --exclude=node_modules -cf - -C packages <pkg> | gzip -9` 的字节数，`逐文件 gzip` 列是每个文件单独 `gzip -9` 后字节数之和。

## (d) CLI release binary 三点（同一口径）

| 点 | 树 | bytes | sha256 | clean build 时间 |
|---|---|---|---|---|
| main 基线 `324f2353a6ce49` | main | 3437896 | `38f54aeaf5a666c7e000d0ad393462a62c42fbec00608e3575472bc6e44e2297` | 1m33s（lead 实测，本工作区无法重建 main，引用其基线） |
| pre-merge dev head（t11 树，本工作区 `oir-216-t05`：t01 axum 地基 + `/api/health` + `/api/version` + t08 CORS/HEAD 加固 + t02/t09/t03/t04，SDK crate 未链接） | dev | 3602440 | `0014b48de93d75646ae1da53fdc33d1761a268efdac9f403d47c1afa9059c596` | 1m28s / 88s wall（t05 记录，日志未留存）；t10 现场 clean 重跑 1m31s / 92s wall（日志未留存）；t11 最终树 clean 重跑 1m29s / 89s wall（日志 `/tmp/oir-216-t11-clean.log`，115 个 `Compiling` 单元、0 个 `Compiling oir-sdk`，`rm -rf "$CARGO_TARGET_DIR"` 后全量 clean，字节与 sha256 一致） |
| 合并后 head（`oir-216-dev` 12a89ae9 = OIR-216 全部工作 + main codemode 提交 32346205，SDK crate 未链接） | dev+main | 3606312 | —（本工作区未重算 sha256） | 增量 release 构建 1m 30s（非 clean，日志 `/tmp/oir-216-dev-merged-verify.log`） |
| 门限（`.github/workflows/release.yml` artifact size gate） | — | 4707436 | — | — |

- **增量（pre-merge dev head，t11 树）**：`3602440 - 3437896 = 164544 B`（+4.79%）。
- **增量（合并后 head）**：`3606312 - 3437896 = 168416 B`（+4.90%）= OIR-216 自身 164544 B + main codemode 提交 32346205 带来的 3872 B（合并 main 只带进它自己的 codemode 代码，OIR-216 归因不受影响）。
- **归因（OIR-216 自身，pre-merge / 合并后相同）**：t01 axum 地基 **164352 B** + t08 CORS/HEAD 加固 **+192 B** = 164544 B（与 pre-merge 实测增量一致；SDK crate 不在 `-p oir` 依赖图内，贡献 0 B）。
- **门限检查**：pre-merge `3602440 <= 4707436` 通过，余量 `1104996 B`；合并后 `3606312 <= 4707436` 通过，余量 `1101124 B`；增量门限 `168416 <= 400000` 通过。
- **合并后严格验证日志（现存）**：`/tmp/oir-216-dev-merged-verify.log` —— `gate ok`、`ok test: 640 passed`、`44 pass`（@oir/sdk）、`5 pass`（@oir/sdk-contract）、release 段 `release_bytes=3606312 delta=168416`、bench `TURN scenario=text median_ms=4.51 / tool 5.37 / long_history 2.91`（n=3，`TURN_DONE binary=release/oir`）。该日志是增量（非 clean）release 构建；clean 编译单元数证据仍以 pre-merge t11 的 `/tmp/oir-216-t11-clean.log` 为准。

```bash
rm -rf "$CARGO_TARGET_DIR"
T0=$(date +%s)
cargo build --release -p oir -Zbuild-std=std,panic_abort > build.log 2>&1
T1=$(date +%s); echo "elapsed_s=$((T1-T0))"                       # 89（cargo 报 1m 29s，日志 /tmp/oir-216-t11-clean.log；t05 记录 88 / 1m 28s，t10 记录 92 / 1m 31s）
stat -c %s "$CARGO_TARGET_DIR/release/oir"                        # 3602440
sha256sum "$CARGO_TARGET_DIR/release/oir" | cut -d' ' -f1         # 0014b48de93d75646ae1da53fdc33d1761a268efdac9f403d47c1afa9059c596
```

## Cargo.lock 与依赖/feature 变化

| 项 | main | axum leg 后 | SDK core crate 后（当前） |
|---|---|---|---|
| `Cargo.lock` 包数（`grep -c '^\[\[package\]\]' Cargo.lock`） | 112（lead 基线记账） | 132（+20，lead 记账） | 133（本工作区实测；+1 = `oir-sdk`） |

- axum leg 的 +20 个 crate 属于 axum/http1 栈；当前 `Cargo.lock` 中可见的 axum/http1 栈 crate：`axum axum-core hyper hyper-util tower tower-layer tower-service http http-body http-body-util httparse httpdate mime sync_wrapper matchit socket2 percent-encoding futures-util futures-sink …`。
- 当前 `Cargo.lock` 关键版本：`axum 0.8.9` / `axum-core 0.5.6` / `hyper 1.13.1` / `hyper-util 0.1.23` / `tower 0.5.3` / `tower-service 0.3.3` / `tower-layer 0.3.3` / `http 1.6.0` / `http-body 1.1.0` / `http-body-util 0.1.5` / `matchit 0.8.4` / `mime 0.3.18` / `sync_wrapper 1.0.3`。
- axum 依赖声明（`apps/oir/Cargo.toml`）：`axum = { version = "0.8", default-features = false, features = ["http1", "tokio"] }` —— 只开 **http1 + tokio**，默认 feature 关闭（`json` / `query` / `form` / `matched-path` 等 extractor 均未启用）。
- SDK core crate：`crates/oir-sdk/Cargo.toml`（`name = "oir-sdk"`，`crate-type = ["rlib", "cdylib"]`，依赖仅 `serde` + `serde_json`，两者 CLI 本来就有），进入 `Cargo.lock`（第 574 行）但**不进入** `cargo tree -p oir`，因此对 CLI binary 字节贡献为 0。

## 复现一键校验

> 注：下列 `# 3602440` / sha256 注释值是 pre-merge t11 树；合并 main codemode 提交 32346205 后本工作区实测 `SZ=3606312`、`delta=168416`（日志 `/tmp/oir-216-dev-merged-verify.log`），两条 `test` 断言仍通过。

```bash
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none"
export CARGO_TARGET_DIR=/tmp/oir-216-target-$(basename "$PWD")
export CARGO_NET_OFFLINE=true
cargo build --release -p oir -Zbuild-std=std,panic_abort
! cargo tree -p oir | grep -q oir-sdk
SZ=$(stat -c %s "$CARGO_TARGET_DIR/release/oir")                       # 3602440
SHA=$(sha256sum "$CARGO_TARGET_DIR/release/oir" | cut -d' ' -f1)       # 0014b48de93d75646ae1da53fdc33d1761a268efdac9f403d47c1afa9059c596
WSZ=$(stat -c %s packages/sdk/wasm/oir_sdk_core.wasm)                  # 149987
echo "release_bytes=$SZ wasm_bytes=$WSZ delta=$((SZ - 3437896))"
test "$SZ" -le 4707436 && test $((SZ - 3437896)) -le 400000
```

## Sync note (post-v0.0.16 GitHub sync)

The layerfs lineage still had the rustc-wrapper polyglot; the GitHub lineage had already removed it (PRs #39/#41: flag via RUSTFLAGS, Windows leg excluded). The sync keeps the GitHub version of .cargo/config.toml, release.yml and score.sh, so the measured sizes above are unchanged in effect: the same -C force-unwind-tables=no reaches the same panic=abort builds, now via RUSTFLAGS instead of the wrapper.

## OIR-219 t05：SDK subscribe 取消语义（TS-only，CLI 尺寸增量 0）

**结论（t05/t09，TS-only）：OIR-219 的 SDK 取消语义 legs 只改 TypeScript SDK 源码/测试/README、契约测试与文档（`packages/sdk/src/client.ts`、`packages/sdk/test/cancel.test.ts`、`packages/sdk/README.md`、`packages/sdk-contract/test/contract.test.ts`、`docs/sdk-size.md`），未改任何 Rust crate、`Cargo.toml`、`Cargo.lock`、`package.json`、`bun.lock`，也未重建 wasm 产物。OIR-219 另含 t04 冷路径修复（Rust，`apps/oir/src/**`），使 release binary 从 3606312 B 增到 3607720 B（+1408 B，sha256 `170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`，t06 实测）；合入 218 后最终树的二进制与尺寸以 `docs/design/oir-219/acceptance.md` 为准。实测 `cargo tree -p oir | grep -c oir-sdk` = **0**；同一口径 clean release 构建 CLI binary = **3606312 B**（sha256 `f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2`），与 OIR-216 合并后 head 基线 **3606312 B** 相比增量 **0 B**（对 main 基线 3437896 B 仍为 168416 B，全部归因 OIR-216，OIR-219 贡献 0 B）；门限 4707436 B 余量 1101124 B。**

- 口径与 §0 相同（Linux x86_64、rustc/cargo 1.100.0、离线、`RUSTC_BOOTSTRAP=1`、`RUSTFLAGS="-Zlocation-detail=none"`、`-Zbuild-std=std,panic_abort`、`opt-level="z"`/`lto="fat"`/`codegen-units=1`/`strip=true`）；target 目录为本腿一次性 clean 目录 `/tmp/oir-219-release`（构建前不存在），实测命令与结果：

```bash
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
export RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none"
export CARGO_TARGET_DIR=/tmp/oir-219-release CARGO_NET_OFFLINE=true
cargo tree -p oir | grep -c oir-sdk          # -> 0
cargo build --release -p oir -Zbuild-std=std,panic_abort   # 1m 33s（94s wall，日志 /tmp/oir-219-release.log）
grep -c 'Compiling oir-sdk' /tmp/oir-219-release.log        # -> 0
stat -c %s "$CARGO_TARGET_DIR/release/oir"                  # -> 3606312
sha256sum "$CARGO_TARGET_DIR/release/oir"                   # -> f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2
```

| 项 | 实测 | 对比 |
|---|---|---|
| `cargo tree -p oir \| grep -c oir-sdk` | 0 | 无 oir-sdk（SDK 仍只在 wasm 路径单独编译） |
| CLI release binary（clean，当前树） | 3606312 B | 对 OIR-216 合并后 head 3606312 B：**+0 B**；对 main 基线 3437896 B：+168416 B（全属 OIR-216，OIR-219 贡献 0 B） |
| clean 构建 `Compiling oir-sdk` | 0 行 | — |
| wasm 产物 `packages/sdk/wasm/oir_sdk_core.wasm` | 149987 B / sha256 `079ef4c8c10f5822742a8d67eab8622cd5686eb11f61dd0c152b1fa963f935b3` | 未改动（与 §(b) 逐字节一致） |

- 本腿验证日志（现存，`verify/t05.sh` 在本工作区运行产生）：`/tmp/oir219-t05-sdktest.log`（52 pass / 0 fail，含新增 `packages/sdk/test/cancel.test.ts` 8 个取消合约用例）、`/tmp/oir219-t05-contract.log`（6 pass / 0 fail，含新增真 daemon SSE 取消+resume 用例）、`/tmp/oir219-t05-build.log`、`/tmp/oir219-t05-tc.log`（typecheck 通过）。
- 当前树（t05 + t09 取消语义，含 parser 加载 / 错误响应体读取的 `Promise.race` 取消路径）按 `packages/sdk/test/*.test.ts` 用例数实测口径为 `cd packages/sdk && bun test` = **55 pass**（baseurl 4 / cancel 11 / client 11 / errors 6 / sse 14 / wasm 9，与 `packages/sdk/README.md` 验证节一致）；`packages/sdk-contract/test/contract.test.ts` = **7 个真 daemon 契约用例**（含 mid-stream 取消+resume）。t05 日志里的 52 pass / 8 取消用例是当时值，追加 3 个取消用例后以 55 为准；仍为 TS-only 改动，CLI binary 增量 0 B（见上表）。

- TS 包体积重测（沿用上面同一组命令；因 README、新增 cancel.test.ts 与 contract.test.ts，旧表 `packages/sdk` / `packages/sdk-contract` 行已失效，以本表为准）：

| 包 | 文件数 | 原始文件字节和 | `tar.gz`（gzip -9）bytes | 逐文件 `gzip -9` 之和 |
|---|---|---|---|---|
| `packages/sdk` | 19 | 247802 | 94119 | 98716 |
| `packages/sdk-example` | 4 | 4492 | 1980 | 2008 |
| `packages/sdk-contract` | 5 | 24335 | 6609 | 6965 |

