# oir vs PI 最终收敛对照 (oir-219 t06, leg1-4 收敛复测)

Date (UTC): 2027-01-02. Host: baihu (Linux x86_64, 36 cores, shared 10-user host).
Runtime: node v24.24.0, bun 1.3.14, rustc 1.100.0 (toolchain
`1.100.0-x86_64-unknown-linux-gnu`), oir `oir 0.0.16`, PI 1.6.0 / 1.12.0.
Harness: `docs/design/oir-219/bench/compare.ts` (same process / same mock SSE
provider / ABBA-alternating order, oir and PI run serially in the same window;
per binary×scenario 1 excluded warm-up rep + `TURN_N=9` timed reps; provider
request assertions text=1 / tool=3 / long_history=1; each rep gets a fresh
temp HOME + config + work dir and oir daemons are stopped untimed afterwards).
Formal convergence口径: **TURN_N=9 (n=9)**, oir vs PI **1.6.0** (matches Jun
Mac); second table repeats the exact same protocol with PI **1.12.0** in the
same window to exclude old-version bias.

## 1. Fresh vanilla release binary identity & freshness

Built on the post-t01..t05 tree with the required flags:

```bash
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t06 \
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
```

- `Finished `release` profile [optimized] target(s) in 1m 42s`, `BUILD_RC=0`.
- Binary: `/tmp/oir-219-target-oir-219-t06/release/oir` (sha256/size/mtime below)
- **sha256**: `170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`
- **size (bytes)**: `3607720` (3.44 MiB)
- **binary mtime (UTC)**: `2027-01-02 07:40:18.747653236 +0000` (epoch `1798875618`)
- **newest source mtime (UTC)**: `2027-01-02 07:38:11.507185753 +0000`
  (epoch `1798875491.507185753`; newest files at build time:
  `apps/oir/src/kernel/store/template.rs`, `apps/oir/src/client/daemon/spawn.rs`,
  `apps/oir/src/client/daemon/spawn_cmd.rs`,
  `apps/oir/src/client/daemon/shared_stores.rs`,
  `apps/oir/src/client/cli/session.rs`)
- **freshness**: binary mtime is **126.5 s newer** than the newest source file
  (build finished after the last source edit); sha256/size/mtime recorded at
  2027-01-02T07:40:21Z, before both benchmark runs.
- Verify re-run note: `bash /home/jun/.oir/relay/oir/219/verify/t06.sh` rebuilt the same tree in the same target dir (new binary mtime 2027-01-02 07:46:49 UTC) and printed the identical `OIR_BIN_SHA256=170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4 OIR_BIN_SIZE=3607720` → the recorded binary identity is reproducible from this tree.
- `oir --version` → `oir 0.0.16`; PI 1.6.0 `--version` → `1.6.0`;
  PI 1.12.0 `--version` → `1.12.0`.

## 2. 主对照表 — oir vs PI 1.6.0, TURN_N=9 (n=9, 正式收敛口径)

Run window: start `2027-01-02T07:40:25Z`, end `2027-01-02T07:42:36Z`.
Load (before): `load average: 12.53, 10.12, 9.14`; (after): `load average: 6.14, 8.56, 8.70`
(shared host, CARGO_PROCS=3 from other projects during the window).

| scenario | oir median (ms) | PI 1.6.0 median (ms) | 比值 ratio (oir/PI) | 每次 runs (n=9 / TURN_N=9, ms) | 判定 + 差距数值 |
|---|---|---|---|---|---|
| text | 25.21 | 649.78 | 0.039 | oir: 69.85, 26.14, 91.12, 21.43, 23.91, 40.22, 25.21, 23.66, 24.58 · PI: 651.39, 678.43, 648.15, 644.07, 637.12, 642.55, 699.10, 650.27, 649.78 | **超越** · oir 快 25.8×（差距 -624.57 ms） |
| tool | 26.95 | 666.51 | 0.040 | oir: 4447.95, 24.97, 21.85, 3424.74, 28.55, 26.95, 25.78, 33.64, 25.79 · PI: 658.62, 668.55, 662.48, 664.92, 669.46, 666.51, 701.85, 683.22, 660.76 | **超越** · oir 快 24.7×（差距 -639.56 ms） |
| long_history | 7.16 | 656.14 | 0.011 | oir: 10.31, 6.18, 11.28, 7.16, 6.19, 6.44, 11.85, 5.61, 7.85 · PI: 667.46, 641.35, 643.46, 633.61, 665.82, 656.14, 676.03, 626.03, 670.03 | **超越** · oir 快 91.6×（差距 -648.98 ms） |

判定口径: 判定词基于同场 ABBA median 对比（oir median ≤ PI median 且差距远超
单次抖动区间则记 **超越**；区间重叠且无显著差距记 追平；仍显著慢于 PI 记
仍落后；协议不可比记 不可比且不计胜负）。三场景 oir 均 **超越**，差距从
+24.7× 到 +91.6×。

### Raw output — PI 1.6.0 run (verbatim)

```
START_UTC=2027-01-02T07:40:25Z
LOAD_BEFORE= 07:40:25 up 2 days,  1:42, 10 users,  load average: 12.53, 10.12, 9.14
CARGO_PROCS=3
OIR_BIN=/tmp/oir-219-target-oir-219-t06/release/oir
PI_BIN=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js
COMPARE_ENV TURN_N=9 TURN_TIMEOUT_MS=30000 version_wall_ms oir=1.35 pi=461.03
RUNS binary=oir scenario=text n=9 runs_ms=69.85,26.14,91.12,21.43,23.91,40.22,25.21,23.66,24.58
RUNS binary=pi scenario=text n=9 runs_ms=651.39,678.43,648.15,644.07,637.12,642.55,699.10,650.27,649.78
COMPARE scenario=text oir_median_ms=25.21 pi_median_ms=649.78 ratio=0.039 winner=oir n=9
SEGMENT binary=oir scenario=text spawn_to_first_req_ms=16.10 first_req_to_exit_ms=9.76 version_wall_ms=1.35
SEGMENT binary=pi scenario=text spawn_to_first_req_ms=616.79 first_req_to_exit_ms=33.84 version_wall_ms=461.03
RUNS binary=oir scenario=tool n=9 runs_ms=4447.95,24.97,21.85,3424.74,28.55,26.95,25.78,33.64,25.79
RUNS binary=pi scenario=tool n=9 runs_ms=658.62,668.55,662.48,664.92,669.46,666.51,701.85,683.22,660.76
COMPARE scenario=tool oir_median_ms=26.95 pi_median_ms=666.51 ratio=0.040 winner=oir n=9
SEGMENT binary=oir scenario=tool spawn_to_first_req_ms=15.70 first_req_to_exit_ms=10.71 version_wall_ms=1.35
SEGMENT binary=pi scenario=tool spawn_to_first_req_ms=606.61 first_req_to_exit_ms=58.08 version_wall_ms=461.03
RUNS binary=oir scenario=long_history n=9 runs_ms=10.31,6.18,11.28,7.16,6.19,6.44,11.85,5.61,7.85
RUNS binary=pi scenario=long_history n=9 runs_ms=667.46,641.35,643.46,633.61,665.82,656.14,676.03,626.03,670.03
COMPARE scenario=long_history oir_median_ms=7.16 pi_median_ms=656.14 ratio=0.011 winner=oir n=9
SEGMENT binary=oir scenario=long_history spawn_to_first_req_ms=2.21 first_req_to_exit_ms=5.03 version_wall_ms=1.35
SEGMENT binary=pi scenario=long_history spawn_to_first_req_ms=620.82 first_req_to_exit_ms=33.32 version_wall_ms=461.03
COMPARE_DONE oir_bin=/tmp/oir-219-target-oir-219-t06/release/oir pi_bin=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js pi_runner=node n=9
RC=0
END_UTC=2027-01-02T07:42:36Z
LOAD_AFTER= 07:42:36 up 2 days,  1:44, 10 users,  load average: 6.14, 8.56, 8.70
[exit code 0]
```

## 3. 第二张表 — oir vs PI 1.12.0 (最新版, 同法 TURN_N=9)

Run window: start `2027-01-02T07:42:38Z`, end `2027-01-02T07:44:57Z`.
Load (before): `load average: 6.69, 8.63, 8.72`; (after): `load average: 12.92, 11.03, 9.65`
(load rose mid-run; absolute ms drifted up for both sides, ratio stayed robust).

| scenario | oir median (ms) | PI 1.12.0 median (ms) | 比值 ratio (oir/PI) | 每次 runs (n=9 / TURN_N=9, ms) | 判定 + 差距数值 |
|---|---|---|---|---|---|
| text | 30.33 | 692.12 | 0.044 | oir: 27.33, 27.55, 30.33, 88.56, 18.22, 47.53, 22.44, 181.52, 108.33 · PI: 692.12, 707.77, 691.77, 668.60, 661.63, 725.41, 655.79, 745.74, 1931.13 | **超越** · oir 快 22.8×（差距 -661.79 ms） |
| tool | 79.23 | 977.15 | 0.081 | oir: 79.66, 55.17, 79.23, 80.55, 34.07, 84.98, 29.36, 103.15, 40.71 · PI: 1483.76, 1089.51, 1464.66, 1256.02, 953.48, 977.15, 787.58, 832.05, 779.26 | **超越** · oir 快 12.3×（差距 -897.92 ms） |
| long_history | 7.11 | 665.23 | 0.011 | oir: 7.10, 7.11, 7.08, 9.63, 6.67, 7.36, 41.24, 7.24, 6.98 · PI: 653.69, 891.00, 665.23, 649.46, 699.84, 653.39, 653.88, 692.27, 886.08 | **超越** · oir 快 93.6×（差距 -658.12 ms） |

Latest-version verdict: PI 1.12.0 does not close the gap — all three scenarios
remain **超越** for oir (22.8× / 12.3× / 93.6×). PI 1.12.0 is slightly *slower*
than 1.6.0 in this window (text 692 vs 650 ms, tool 977 vs 667 ms; the tool
number is load-inflated on both sides), so the 1.6.0 table is not an
old-version artifact.

### Raw output — PI 1.12.0 run (verbatim)

```
START_UTC=2027-01-02T07:42:38Z
LOAD_BEFORE= 07:42:38 up 2 days,  1:44, 10 users,  load average: 6.69, 8.63, 8.72
CARGO_PROCS=3
OIR_BIN=/tmp/oir-219-target-oir-219-t06/release/oir
PI_BIN=/home/jun/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js
COMPARE_ENV TURN_N=9 TURN_TIMEOUT_MS=30000 version_wall_ms oir=1.40 pi=670.99
RUNS binary=oir scenario=text n=9 runs_ms=27.33,27.55,30.33,88.56,18.22,47.53,22.44,181.52,108.33
RUNS binary=pi scenario=text n=9 runs_ms=692.12,707.77,691.77,668.60,661.63,725.41,655.79,745.74,1931.13
COMPARE scenario=text oir_median_ms=30.33 pi_median_ms=692.12 ratio=0.044 winner=oir n=9
SEGMENT binary=oir scenario=text spawn_to_first_req_ms=22.81 first_req_to_exit_ms=10.56 version_wall_ms=1.40
SEGMENT binary=pi scenario=text spawn_to_first_req_ms=656.72 first_req_to_exit_ms=35.80 version_wall_ms=670.99
RUNS binary=oir scenario=tool n=9 runs_ms=79.66,55.17,79.23,80.55,34.07,84.98,29.36,103.15,40.71
RUNS binary=pi scenario=tool n=9 runs_ms=1483.76,1089.51,1464.66,1256.02,953.48,977.15,787.58,832.05,779.26
COMPARE scenario=tool oir_median_ms=79.23 pi_median_ms=977.15 ratio=0.081 winner=oir n=9
SEGMENT binary=oir scenario=tool spawn_to_first_req_ms=28.93 first_req_to_exit_ms=25.43 version_wall_ms=1.40
SEGMENT binary=pi scenario=tool spawn_to_first_req_ms=905.03 first_req_to_exit_ms=81.48 version_wall_ms=670.99
RUNS binary=oir scenario=long_history n=9 runs_ms=7.10,7.11,7.08,9.63,6.67,7.36,41.24,7.24,6.98
RUNS binary=pi scenario=long_history n=9 runs_ms=653.69,891.00,665.23,649.46,699.84,653.39,653.88,692.27,886.08
COMPARE scenario=long_history oir_median_ms=7.11 pi_median_ms=665.23 ratio=0.011 winner=oir n=9
SEGMENT binary=oir scenario=long_history spawn_to_first_req_ms=2.35 first_req_to_exit_ms=4.49 version_wall_ms=1.40
SEGMENT binary=pi scenario=long_history spawn_to_first_req_ms=630.58 first_req_to_exit_ms=33.58 version_wall_ms=670.99
COMPARE_DONE oir_bin=/tmp/oir-219-target-oir-219-t06/release/oir pi_bin=/home/jun/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js pi_runner=node n=9
RC=0
END_UTC=2027-01-02T07:44:57Z
LOAD_AFTER= 07:44:57 up 2 days,  1:46, 10 users,  load average: 12.92, 11.03, 9.65
[exit code 0]
```

## 4. Coarse segment table (same runs, medians over n=9)

`spawn_to_first_req_ms` = spawn → first provider request arrival (process start +
config load + session open; warm daemon connect for oir long_history).
`first_req_to_exit_ms` = first provider request → process exit (model + tool +
finish). `version_wall_ms` = `<binary> --version` wall clock (median of 3).

| scenario | side | spawn→首请求 ms (PI 1.6.0 run) | 首请求→exit ms | --version 墙钟 ms | 证据等级 |
|---|---|---|---|---|---|
| text | oir | 16.10 | 9.76 | 1.35 | 高 (harness 直接计时) / 中 (version 代理) |
| text | pi 1.6.0 | 616.79 | 33.84 | 461.03 | 高 / 中 |
| tool | oir | 15.70 | 10.71 | 1.35 | 高 / 中 |
| tool | pi 1.6.0 | 606.61 | 58.08 | 461.03 | 高 / 中 |
| long_history | oir | 2.21 | 5.03 | 1.35 | 高 / 中 |
| long_history | pi 1.6.0 | 620.82 | 33.32 | 461.03 | 高 / 中 |
| text | oir (PI 1.12.0 run) | 22.81 | 10.56 | 1.40 | 高 / 中 |
| text | pi 1.12.0 | 656.72 | 35.80 | 670.99 | 高 / 中 |
| tool | oir (PI 1.12.0 run) | 28.93 | 25.43 | 1.40 | 高 / 中 |
| tool | pi 1.12.0 | 905.03 | 81.48 | 670.99 | 高 / 中 |
| long_history | oir (PI 1.12.0 run) | 2.35 | 4.49 | 1.40 | 高 / 中 |
| long_history | pi 1.12.0 | 630.58 | 33.58 | 670.99 | 高 / 中 |

证据等级说明: **高** = compare.ts 在同进程直接记录 spawn / mock fetch 到达 /
proc.exited 三个时间戳并取中位数；**中** = `--version` 代理（3 次中位数，仅
进程启动下限）；**低** = 代码路径推断（未单独插桩，不作判定依据）。

## 5. 口径差表注 (不等价说明; 不计胜负, 仅解释绝对 ms)

| 口径项 | oir | PI | 是否计入判定 |
|---|---|---|---|
| 运行时 | 单个 Rust release 二进制（3.44 MiB，无解释器） | node v24.24.0 + ~10 MB JS bundle（unpacked ~24.8 MB） | 不计入（是真实体验差，但不是胜负依据） |
| daemon | 有 daemon；一次 one-shot 后会为该临时 HOME 留下 daemon，long_history 15 个 setup turn 之后 timed 第 16 turn 走 **warm daemon**（spawn→首请求 2.21 ms） | **无 daemon**；每个 turn（含 15 个 setup turn 和 timed 第 16 turn）都是冷 node 进程 + 从磁盘加载 session 文件 | 不计入（口径差，不是模型更便宜） |
| 协议 wire | 同一进程内同一 `Bun.serve` mock SSE（相同 chunk 形状、usage chunk、`[DONE]`），请求数断言 1 / 3 / 1 | 同左 | 已等价，不构成口径差 |
| 请求体 | oir 自己的 config/prompt | PI 自带 system prompt + tool 定义（body 更大） | 不计入 |
| 宿主机 | 共享宿主机（同期其他项目 cargo/rustc；run1 load 12.53→6.14，run2 6.69→12.92） | 同左，同一时间窗 ABBA 交替 | 绝对 ms 仅同 host/load 窗口内可比；比值 (oir/PI) 为同窗配对，对 load 稳健 |
| 结论口径 | 跨实现绝对毫秒**不可比**（不等价）；判定只用同场 ABBA median 比值与差距 | 同左 | — |

## 6. 下一刀候选点 / 自我否定 (仍落后场景: 无)

本树三场景全部 **超越**，没有 仍落后 场景，故无强制代码级下一刀。仍记录
两条基于本次数据 + 代码路径的候选（供后续收紧，非本轮判定依据）：

1. **一次性冷启动 spawn→首请求 15.7–16.1 ms（text/tool），warm long_history
   仅 2.21 ms** — 分段数字证据等级 **高**（§4 表中 `compare.ts` harness 直接计时的分段
   中位数，n=9）；把差值 13.9 ms 归因到「冷路径 daemon spawn/wait vs warm 连接」是
   **中**（代码路径推断，未插桩定位）。候选点:
   `apps/oir/src/client/daemon/spawn.rs:71`（`connect_or_spawn`：connect
   失败即 `spawn_daemon` + `wait_ready` 5 s 轮询）；调用入口
   `apps/oir/src/client/cli/session.rs:80`（`prespawn_daemon`）与
   `apps/oir/src/client/cli/session.rs:129`（`run_turn`）。
2. **tool 场景个别 reps 长尾** — run1 oir tool 两次 4447.95 / 3424.74 ms、
   run2 oir tool 中位数 79.23 ms（load 12.9）+ oir text 181.52/108.33 ms、
   PI text 一次 1931.13 ms；证据等级 **低**（共享宿主机争用，未插桩定位；
   中位数不受影响，但说明单次墙钟有秒级长尾）。候选点仍是冷路径
   daemon 启动等待 `apps/oir/src/client/daemon/spawn.rs:71` 与
   `apps/oir/src/client/daemon/spawn.rs:239`（`wait_ready` 轮询间隔）。

自我否定: 本次 gain（超越 12.3×–93.6×）并非由 walk 参数或窗口挑选伪造 ——
PI 侧下限由冷 node 启动（--version 461–671 ms）+ ~10 MB bundle 决定，
oir 侧优势在两次独立运行、四种 PI/binary 组合下稳定；但 oir 的 warm-daemon
long_history（7.11–7.16 ms）不能当作"模型/会话更快"的纯收益，口径差已单列；
绝对毫秒随共享宿主机 load 漂移（tool run2 中位数 79.23 vs run1 26.95），
判定只用同窗 ABBA 比值。

## 7. 复现命令

```bash
cd <workspace root>
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
# 1) fresh release build (freshness: binary mtime > newest source mtime)
CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t06 \
RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
B=/tmp/oir-219-target-oir-219-t06/release/oir
sha256sum "$B"; stat -c '%s %y' "$B"; "$B" --version
find apps crates -type f \( -name '*.rs' -o -name 'Cargo.toml' -o -name 'build.rs' \) \
  -printf '%T@ %p\n' | sort -rn | head -3
# 2) formal convergence run: oir vs PI 1.6.0, TURN_N=9 (same window, ABBA)
OIR_BIN="$B" PI_BIN="$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js" \
  TURN_N=9 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/compare.ts
# 3) latest-version run: oir vs PI 1.12.0, TURN_N=9
OIR_BIN="$B" PI_BIN="$HOME/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js" \
  TURN_N=9 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/compare.ts
# 4) gate
bash /home/jun/.oir/relay/oir/219/verify/t06.sh
```
