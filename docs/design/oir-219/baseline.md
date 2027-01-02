# oir vs PI 双边基线对照 (oir-219)

Date (UTC): 2027-01-02. Host: baihu (Linux x86_64, shared host, 10 users).
Runtime: node v24.24.0, bun 1.3.14, rustc 1.100.0 (via rustup toolchain on PATH).
Harness: `docs/design/oir-219/bench/compare.ts` — one `Bun.serve` mock SSE
provider in the same process; both binaries are spawned directly and run
serially in the same process/time window, same scenario set as
code-slim-199 `bench/turn.ts` (oir) and oir-219 `bench/pi-turn.ts` (PI):
`text` / `tool` / `long_history`, provider request-count assertions 1 / 3 / 1.

## Build (fresh vanilla release oir) and binary freshness

Build command (CARGO_TARGET_DIR is a /tmp dir, same path the verify script uses):

```bash
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t02 \
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
```

- `Finished release profile [optimized] target(s) in 1m 32s`.
- Binary: `/tmp/oir-219-target-oir-219-t02/release/oir`
- size (bytes): **3,606,312** (3.44 MiB)
- sha256: **f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2**
- binary mtime (UTC): **2027-01-02 06:56:36.325845606 +0000** (epoch 1798872996)
- newest source file mtime (UTC): **2027-01-02 03:58:50.986993841 +0000**
  (epoch 1798862330.987, e.g. `crates/oir-sdk/src/types.rs`, `Cargo.toml`,
  `Cargo.lock`; `find apps crates -type f \( -name '*.rs' -o -name 'Cargo.toml' -o -name 'build.rs' \) -printf '%T@ %p\n' | sort -rn | head -1`)
- Freshness check: binary mtime is **10,665 s (10,665.3 s ≈ 2 h 57 m 45 s) newer** than the
  newest source file → binary is fresh vs the source tree.
- `oir --version` → `oir 0.0.16`.

## 版本、体积对照 (oir vs PI)

| item | oir (release binary) | PI 1.6.0 (main 口径, matches Jun Mac) |
|---|---|---|
| version | `oir 0.0.16` | `1.6.0` (`node dist/bundle/cli.js --version`) |
| runtime | single static Rust binary (no interpreter) | node v24.24.0 (`engines.node >=22.19`; bun crashes on PI bundle) |
| binary/tgz size (bytes) | **3,606,312** (release binary) | tgz **7,965,591** (`npm pack`, value from `pi-discovery.md` §2; tgz artifact not kept on host) |
| dist size (bytes) | n/a | `dist/` **19,962,188**, `dist/bundle/` **10,030,716** |
| unpacked size (bytes) | n/a | **24,815,212** (1,328 files) |
| sha256 | `f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2` | n/a (npm package; not tarball-hashed here) |
| mtime | 2027-01-02 06:56:36 UTC | 2027-01-02 06:42 UTC (unpacked) |

## Official run (TURN_N=5, same window, ABBA order)

- Command:
  `OIR_BIN=/tmp/oir-219-target-oir-219-t02/release/oir PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/compare.ts`
- Start (UTC): 2027-01-02T06:58:45Z. End (UTC): 2027-01-02T06:59:54Z.
- Load (before): `06:58:45 up 2 days, 1:00, 10 users, load average: 5.30, 5.27, 4.87`
- Load (after): `06:59:54 up 2 days, 1:01, 10 users, load average: 4.72, 5.04, 4.82`
- Shared-host note: other projects' cargo/rustc processes were running
  (`CARGO_PROCS=3` at start) — load ~5 on a 10-user host.
- Protocol: per binary×scenario 1 **excluded warmup** rep, then TURN_N=5
  timed reps; rep order ABBA-alternating (rep 0 oir→pi, rep 1 pi→oir, ...);
  every rep uses a fresh temp HOME + config + work dir; oir daemon stopped
  (`serve stop`, untimed) before temp tree removal.

### Raw output (verbatim)

```
START_UTC=2027-01-02T06:58:45Z
LOAD_BEFORE= 06:58:45 up 2 days,  1:00, 10 users,  load average: 5.30, 5.27, 4.87
CARGO_PROCS=3
OIR_BIN=/tmp/oir-219-target-oir-219-t02/release/oir
PI_BIN=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js
COMPARE_ENV TURN_N=5 TURN_TIMEOUT_MS=30000 version_wall_ms oir=1.42 pi=403.09
RUNS binary=oir scenario=text n=5 runs_ms=18.81,22.30,27.97,26.84,23.29
RUNS binary=pi scenario=text n=5 runs_ms=604.96,585.63,583.03,595.72,602.99
COMPARE scenario=text oir_median_ms=23.29 pi_median_ms=595.72 ratio=0.039 winner=oir n=5
SEGMENT binary=oir scenario=text spawn_to_first_req_ms=14.60 first_req_to_exit_ms=8.45 version_wall_ms=1.42
SEGMENT binary=pi scenario=text spawn_to_first_req_ms=562.78 first_req_to_exit_ms=32.34 version_wall_ms=403.09
RUNS binary=oir scenario=tool n=5 runs_ms=39.56,29.86,19.79,23.70,121.51
RUNS binary=pi scenario=tool n=5 runs_ms=623.44,632.59,616.47,645.70,635.64
COMPARE scenario=tool oir_median_ms=29.86 pi_median_ms=632.59 ratio=0.047 winner=oir n=5
SEGMENT binary=oir scenario=tool spawn_to_first_req_ms=14.56 first_req_to_exit_ms=9.81 version_wall_ms=1.42
SEGMENT binary=pi scenario=tool spawn_to_first_req_ms=574.05 first_req_to_exit_ms=58.53 version_wall_ms=403.09
RUNS binary=oir scenario=long_history n=5 runs_ms=7.40,10.23,7.48,15.88,6.25
RUNS binary=pi scenario=long_history n=5 runs_ms=582.97,626.33,611.45,627.25,606.56
COMPARE scenario=long_history oir_median_ms=7.48 pi_median_ms=611.45 ratio=0.012 winner=oir n=5
SEGMENT binary=oir scenario=long_history spawn_to_first_req_ms=2.16 first_req_to_exit_ms=5.35 version_wall_ms=1.42
SEGMENT binary=pi scenario=long_history spawn_to_first_req_ms=580.37 first_req_to_exit_ms=31.24 version_wall_ms=403.09
COMPARE_DONE oir_bin=/tmp/oir-219-target-oir-219-t02/release/oir pi_bin=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js pi_runner=node n=5
RC=0
END_UTC=2027-01-02T06:59:54Z
LOAD_AFTER= 06:59:54 up 2 days,  1:01, 10 users,  load average: 4.72, 5.04, 4.82
```

### 三场景对照表 (TURN_N=5, 每 binary×scenario 1 次 excluded warmup)

| scenario | oir median (ms) | PI median (ms) | ratio (oir/PI) | winner (胜负) | n | oir runs (ms) | PI runs (ms) |
|---|---|---|---|---|---|---|---|
| `text` | 23.29 | 595.72 | 0.039 | oir | 5 | 18.81, 22.30, 27.97, 26.84, 23.29 | 604.96, 585.63, 583.03, 595.72, 602.99 |
| `tool` | 29.86 | 632.59 | 0.047 | oir | 5 | 39.56, 29.86, 19.79, 23.70, 121.51 | 623.44, 632.59, 616.47, 645.70, 635.64 |
| `long_history` (timed 16th turn) | 7.48 | 611.45 | 0.012 | oir | 5 | 7.40, 10.23, 7.48, 15.88, 6.25 | 582.97, 626.33, 611.45, 627.25, 606.56 |

- Median口径: median over the TURN_N=5 timed reps; ratio = oir_median / pi_median;
  winner = lower median. Both sides used the same TURN_N=5 and the same mock
  server / scenario prompts in one process.
- oir wins all three scenarios by 21×–82× (text 25.58×, tool 21.19×, long_history
  81.74×). PI's floor is ~580–660 ms, dominated
  by cold node startup (~0.40 s `--version`) + loading the ~10 MB JS bundle.

## 冷启动粗分段表 (coarse segments, with evidence levels)

Segments from the same run (medians over the 5 timed reps):

- `spawn_to_first_req_ms` = spawn → first provider request arrival at the mock
  server: covers **进程启动 + 配置加载 + 会话打开** (plus oir daemon connect
  if warm).
- `first_req_to_exit_ms` = first provider request arrival → process exit:
  covers **模型调用（首 token / 首请求起）+ 工具执行 + 收尾/退出**.
- `version_wall_ms` = `<binary> --version` wall clock (median of 3), a proxy
  for pure **进程启动** without config/session/model work.

| binary | scenario | spawn→首请求 ms (进程启动+配置加载+会话打开) | 首请求→exit ms (模型调用+工具+收尾) | --version 墙钟 ms (进程启动代理) | 证据等级 |
|---|---|---|---|---|---|
| oir | `text` | 14.60 | 8.45 | 1.42 | 高 (前后两段 harness 直接计时) / 中 (version) / 低 (内部拆分推断) |
| pi | `text` | 562.78 | 32.34 | 403.09 | 高 (前后两段 harness 直接计时) / 中 (version) / 低 (内部拆分推断) |
| oir | `tool` | 14.56 | 9.81 | 1.42 | 高 / 中 / 低 |
| pi | `tool` | 574.05 | 58.53 | 403.09 | 高 / 中 / 低 |
| oir | `long_history` | 2.16 | 5.35 | 1.42 | 高 / 中 / 低 |
| pi | `long_history` | 580.37 | 31.24 | 403.09 | 高 / 中 / 低 |

证据等级说明:

- **高** = harness 直接计时: 三个时间戳（spawn `performance.now()`、mock
  server `fetch` 到达时刻、`proc.exited` 时刻）由 `compare.ts` 在同一进程内
  直接记录，段值取 5 次重复的中位数。
- **中** = `--version` 代理: 只测进程启动+版本打印的墙钟（3 次中位数），
  不含配置加载 / 会话打开 / 模型调用，只能近似"进程启动"下限。
- **低** = 代码推断: 段内如何再拆分（如 PI 的 node bootstrap vs bundle 解析，
  oir 的 CLI 解析 vs config 读取 vs session 打开）未单独插桩，仅由代码路径/
  运行时布局推断。

分段解读（低置信度推断 + 可核对的数值）:

- PI: `--version` 403 ms 占 `spawn→首请求`（563–580 ms）的大头 → 冷 node
  启动 + 加载 ~10 MB bundle 是主要成本；`首请求→exit` 仅 31–59 ms。
- oir: `--version` 1.42 ms；`text`/`tool` 的 `spawn→首请求` 约 14.6 ms
  含配置加载+会话打开；`long_history` 官方 median **7.48 ms**（分段和
  2.16+5.35=7.51 ms，分段各自取中位数）里 `spawn→首请求` 仅 2.16 ms，
  因为 15 个 setup turn 之后该临时 HOME 的 daemon 已热（warm daemon 路径），
  CLI 直接连 daemon。
- 注意: 段中位数之和与总中位数因分别取中位数可略有差异（如 PI text
  562.78+32.34=595.12 vs 总 median 595.72）。
- oir 的 `tool` 有一次 121.51 ms 离群（共享宿主机 load ~5，其他项目
  rustc 并发），未影响中位数 29.86 ms。

## 协议等价性 / 口径差表注

Mock SSE wire 完全相同（`content-type: text/event-stream`、`choices[].delta.content`
或拆分 `tool_calls`、finish chunk、usage-only chunk、`data: [DONE]`），场景请求数
断言一致（1 / 3 / 1），但两边的运行时与冷热路径**不等价**，口径差如下:

| scenario | model calls | provider requests asserted | oir 路径 | PI 路径 | 等价性 / 口径差 |
|---|---|---|---|---|---|
| `text` | 1 | 1 | 新临时 HOME+cfg+work，one-shot oir 二进制 `-p "hi" --output-format json`，1 次 SSE 请求 | 新临时 HOME+work，冷 `node cli.js -p "hi" --model mock/m --no-session`，1 次 SSE 请求 | wire + 请求数等价；PI 每次付冷 node 启动（~0.40 s version 代理），oir 是单二进制（1.42 ms）；请求 body 各自带自己的 system prompt/tool schema，字节数不同 |
| `tool` | 3 | 3 | 同一 oir 进程内 read→read→text，3 次请求 | 同一冷 node 进程内 read→read→text，3 次请求 | wire + 3 次请求等价；PI 的 `首请求→exit` 58.53 ms 含其内置 read 工具执行，oir 9.81 ms |
| `long_history` | 16 (15 untimed + 1 timed) | 1 (timed turn) | 15 个 setup turn 写同一 session，timed 第 16 turn **可能命中 warm daemon**（实测 spawn→首请求仅 2.16 ms） | 15 个 setup turn 各是一个冷 node 进程写 session JSONL；timed 第 16 turn 仍是冷 node 进程，先从盘加载 session 文件（spawn→首请求 580 ms） | mock wire 与 timed 请求数等价；**PI 无 daemon**，long_history 是冷 node + session 加载，oir 是 warm daemon 路径 → long_history 的 7.48 vs 611.45 ms 包含此口径差 |

要点:

- PI 没有 daemon；每个 turn（含 long_history 每个 setup turn 和 timed 第 16
  turn）都是冷 node 进程。oir 的 long_history timed turn 走 warm daemon，
  所以 oir 的 long_history（7.48 ms）比它自己的 text（23.29 ms）还快 —
  这是 warm daemon vs fresh HOME 的差异，不是模型更便宜。
- 运行时不同: oir 是单个 Rust release 二进制（3,606,312 B），PI 是 node
  v24.24.0 + ~10 MB JS bundle（unpacked 24,815,212 B）；`--version` 墙钟
  1.42 ms vs 403.09 ms 即冷启动差距的代理。
- 同场公平性: 同一 compare.ts 进程、同一 mock server、同一时段、ABBA 交替
  顺序、TURN_N=5 两边一致、各自 1 次 excluded warmup；但共享宿主机 load
  ~5（其他项目 cargo/rustc 并发），绝对 ms 仅在同 host/load 窗口内可比。
- 跨实现绝对毫秒仅代表"冷进程端到端"体验差异，不是纯模型往返对比。

## 复现性 / 噪声 (第二次同场 TURN_N=5 对照)

同一天更早一次 TURN_N=5（06:57:13Z–06:58:28Z，load 5.83→5.43，运行期间
其他项目 cargo test/rustc 并发，load 未落入当天日志的 END 行）:

- `COMPARE scenario=text oir_median_ms=45.01 pi_median_ms=661.88 ratio=0.068 winner=oir n=5`
  （oir runs: 1794.07, 373.83, 45.01, 30.30, 33.91 — 前两 rep 异常慢，疑似
  该时段共享盘/CPU 争用，中位数仍取 45.01）
- `COMPARE scenario=tool oir_median_ms=28.45 pi_median_ms=662.92 ratio=0.043 winner=oir n=5`
  （oir runs: 38.09, 28.45, 24.36, 68.32, 20.14）
- `COMPARE scenario=long_history oir_median_ms=7.94 pi_median_ms=655.62 ratio=0.012 winner=oir n=5`
  （oir runs: 6.50, 11.35, 7.94, 11.76, 6.83）

两次对比: 三场景 winner 全部为 oir；PI 中位数稳定在 595–663 ms；oir 中位数
23–45 ms（text）、28–30 ms（tool）、7.5–7.9 ms（long_history），量级稳定，
但 oir 绝对值在宿主机有并发构建时会漂（本文件以带完整 load before/after
的 06:58:45Z 运行为官方口径）。Request-count 断言 1/3/1 在两次运行中均通过。