# oir-219 最终验收留证 (t08, 发布前)

Date (UTC): 2027-01-02 (acceptance recorded 2027-01-02T08:38Z–08:40Z, after the
final code state of the tree). Host: baihu (Linux x86_64, 36 cores, shared
10-user host). Runtime: rustc 1.100.0 (toolchain
`1.100.0-x86_64-unknown-linux-gnu`), bun 1.3.14, node v24.24.0.

Tree under test: merged dev tree = OIR-219 dev head `1226a8cc` + 218 published
main `3203e7c0` (merged by lead; `scripts/e2e.sh`, `docs/testing.md`,
`scripts/e2e-stress.ts` present). This leg changed **only** this file
(`docs/design/oir-219/acceptance.md`); no code was touched.

Log label lines (required, machine-read):

```
gate_log=/tmp/oir219-t08-e2e-logs/gate.log
e2e_log=/tmp/oir219-t08-e2e.log
bench_log=/tmp/oir219-t08-bench.log
```

## 0. Date / load

| point | UTC | uptime load average |
|---|---|---|
| release build start | 2027-01-02T08:31:09Z | 8.04, 8.46, 7.45 |
| build done / e2e launch | 2027-01-02T08:32:55Z | 7.07, 8.23, 7.49 |
| e2e end (`E2E_ALL_OK`) | 2027-01-02T08:38:28Z | 6.11, 7.45, 7.48 |
| turn bench end (`TURN_DONE`) | 2027-01-02T08:38:34Z | 5.86, 7.37, 7.46 |

Load stayed well under the 30 retry threshold for the whole run.

## 1. Fresh release build (exit 0)

Command (PATH = rustup 1.100.0 toolchain first, then `$HOME/.cargo/bin`,
mise shims/installs, /usr/local/bin, /usr/bin, /bin; `HOME=/home/jun`,
`CARGO_HOME=/home/jun/.cargo`, `RUSTUP_HOME=/home/jun/.rustup`,
`MISE_STATE_DIR=/home/jun/.local/state/mise`, `RUSTC_BOOTSTRAP=1`,
`CARGO_BUILD_JOBS=6`; `OIR_CONFIG_DIR`/`XDG_CONFIG_HOME` unset):

```bash
cd <workspace root>
export CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t08
rm -rf "$CARGO_TARGET_DIR"                      # fresh target dir
RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
```

- exit code: `0`; build log: `/tmp/oir219-t08-build.log`
  (last line: `Finished `release` profile [optimized] target(s) in 1m 41s`)
- binary: `/tmp/oir-219-target-oir-219-t08/release/oir`
- **sha256**: `170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`
  (byte-identical to the `final-comparison.md` t06 binary, i.e. reproducible
  from this tree)
- **size**: `3607720` bytes (3.44 MiB)
- **binary mtime (UTC)**: `2027-01-02 08:32:50.854105853 +0000` (epoch `1798878770`)
- **newest source mtime (UTC)**: `2027-01-02 08:26:40 UTC` (epoch
  `1798878400.707030302`; newest files at build time
  `apps/oir/tests/unit/tools/tests/mod.rs`,
  `apps/oir/tests/unit/kernel/codemode/api_tests.rs`,
  `apps/oir/tests/daemon_e2e/main.rs`)
- **freshness**: binary mtime / build completion is **370 s newer** than the
  newest source file → the recorded binary was built from this tree state.
- `"$BIN" --version` → `oir 0.0.16`

## 2. Full gate + e2e — one run, exit 0

Command (deps linked with
`ln -sfn <relay deps>/root/node_modules node_modules` beforehand,
`CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t08`,
`OIR_BIN=$CARGO_TARGET_DIR/release/oir`,
`OIR_E2E_LOG_DIR=/tmp/oir219-t08-e2e-logs`, `TURN_N=9`,
`OIR_E2E_CHROME=/opt/ms-playwright/chromium_headless_shell-1260/chrome-headless-shell-linux64/chrome-headless-shell`):

```bash
bash scripts/e2e.sh > /tmp/oir219-t08-e2e.log 2>&1
```

- exit code: `0`; stdout log: `/tmp/oir219-t08-e2e.log` — `e2e_log=/tmp/oir219-t08-e2e.log`
- default stages `gate sdk-contract panel-e2e bench`, key output lines (verbatim):

```
== gate ==
ok gate
  log: /tmp/oir219-t08-e2e-logs/gate.log
== sdk-contract ==
ok sdk-contract
  log: /tmp/oir219-t08-e2e-logs/sdk-contract.log
== panel-e2e ==
ok panel-e2e
  log: /tmp/oir219-t08-e2e-logs/panel-e2e.log
== bench ==
ok bench
  log: /tmp/oir219-t08-e2e-logs/bench.log
E2E_ALL_OK
```

### 2.1 gate stage = full `bash scripts/check.sh` (10 default stages), log `/tmp/oir219-t08-e2e-logs/gate.log`

```
== fmt ==
ok fmt
== clippy ==
ok clippy
== test ==
  temp HOME: /tmp/tmp.Tum5KFd92r
ok test: 647 passed
== lite ==
ok lite
== features ==
  ok features:check
  ok features:drift
  ok feature-gate
  ok typecheck
ok features
== guardrail ==
ok guardrail
== lint ==
  ok turbo lint
  ok site schema:check
ok lint
== lines300 ==
ok lines300: 570 files, max 300 lines
== boundary ==
ok boundary
== panel ==
ok panel
gate ok
```

Key line: `gate ok` (exit 0).

### 2.2 sdk-contract stage, log `/tmp/oir219-t08-e2e-logs/sdk-contract.log`

`bun test packages/sdk-contract/test/contract.test.ts` against the fresh
release binary as `OIR_BIN`: **7 pass, 0 fail**, 112 `expect()` calls
(sessions.list / sessions.jobs / events.subscribe resume + cancel /
health+version / wasm parser path / raw HTTP CORS+404).

### 2.3 panel-e2e stage, log `/tmp/oir219-t08-e2e-logs/panel-e2e.log`

`cd apps/panel && bun run e2e:web` against a real daemon + headless Chrome:
`STEP 1`..`STEP 10` all `PASS` (last: `STEP 10 PASS LIVE SSE: marker ... arrived
in open detail DOM while page stayed open`), final line `E2E PASS`.

### 2.4 bench stage, log `/tmp/oir219-t08-e2e-logs/bench.log`

Same fresh binary, `TURN_N=9`:

```
TURN scenario=text median_ms=30.46 n=9 runs_ms=58.21,56.85,23.77,31.22,24.38,30.46,60.93,21.89,23.04
TURN scenario=tool median_ms=24.16 n=9 runs_ms=21.92,23.59,65.93,22.26,24.57,24.16,24.53,23.05,30.60
TURN scenario=long_history median_ms=7.11 n=9 runs_ms=8.19,6.75,8.19,6.11,17.92,6.62,43.62,6.65,7.11
TURN_DONE binary=release/oir n=9
```

## 3. Turn bench re-run — `TURN_N=9`, exit 0

Command:

```bash
OIR_BIN=/tmp/oir-219-target-oir-219-t08/release/oir TURN_N=9 TURN_TIMEOUT_MS=30000 \
  bun docs/design/code-slim-199/bench/turn.ts > /tmp/oir219-t08-bench.log 2>&1
```

- exit code: `0`; log: `/tmp/oir219-t08-bench.log` — `bench_log=/tmp/oir219-t08-bench.log`
- window: 2027-01-02T08:38:31Z → 2027-01-02T08:38:34Z
- raw output (verbatim):

```
TURN scenario=text median_ms=23.43 n=9 runs_ms=22.75,22.72,23.61,55.13,27.44,23.25,21.42,26.07,23.43
TURN scenario=tool median_ms=26.61 n=9 runs_ms=22.35,22.52,25.90,27.74,22.41,59.74,28.95,27.89,26.61
TURN scenario=long_history median_ms=7.42 n=9 runs_ms=8.03,10.66,5.27,7.22,5.50,7.89,8.05,7.42,5.94
TURN_DONE binary=release/oir n=9
```

| scenario | median (ms) | n | runs (ms) |
|---|---|---|---|
| text | 23.43 | 9 | 22.75, 22.72, 23.61, 55.13, 27.44, 23.25, 21.42, 26.07, 23.43 |
| tool | 26.61 | 9 | 22.35, 22.52, 25.90, 27.74, 22.41, 59.74, 28.95, 27.89, 26.61 |
| long_history | 7.42 | 9 | 8.03, 10.66, 5.27, 7.22, 5.50, 7.89, 8.05, 7.42, 5.94 |

Both TURN_N=9 runs on this binary agree within shared-host noise
(text 23.43 vs 30.46 ms, tool 26.61 vs 24.16 ms, long_history 7.42 vs 7.11 ms);
absolute ms drift with host load, the three-scenario shape does not.

## 4. `cargo tree -p oir | grep -c oir-sdk`

```bash
cargo tree -p oir > /tmp/oir219-t08-cargotree.log 2>&1   # exit 0
grep -c oir-sdk /tmp/oir219-t08-cargotree.log            # -> 0
```

- `cargo tree -p oir | grep -c oir-sdk` = **0** (the oir crate does not depend
  on `oir-sdk`; SDK is TS-only per `docs/sdk-size.md`).
- log: `/tmp/oir219-t08-cargotree.log`

## 5. Binary identity cross-check

`sha256sum` of the acceptance binary re-checked after the e2e + bench runs:
`170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`
(size `3607720`), i.e. the same fresh release binary served
`scripts/e2e.sh` (gate/sdk-contract/panel-e2e/bench) and the explicit
`turn.ts` bench.

## 6. Commands, logs, exit codes

| # | command | log | exit |
|---|---|---|---|
| 1 | `cargo build --release -p oir -Zbuild-std=std,panic_abort` (fresh target dir) | `/tmp/oir219-t08-build.log` | 0 |
| 2 | `bash scripts/e2e.sh` (gate sdk-contract panel-e2e bench) | `/tmp/oir219-t08-e2e.log` (gate stage: `/tmp/oir219-t08-e2e-logs/gate.log`) | 0 |
| 3 | `OIR_BIN=... TURN_N=9 TURN_TIMEOUT_MS=30000 bun docs/design/code-slim-199/bench/turn.ts` | `/tmp/oir219-t08-bench.log` | 0 |
| 4 | `cargo tree -p oir` + `grep -c oir-sdk` | `/tmp/oir219-t08-cargotree.log` | 0 (`0`) |

Verified facts in one place: `gate ok`, `E2E_ALL_OK` (stages `ok gate`,
`ok sdk-contract`, `ok panel-e2e`, `ok bench`), TURN medians
text 23.43 / tool 26.61 / long_history 7.42 ms (n=9) + `TURN_DONE`,
`grep -c oir-sdk` = 0, binary sha256
`170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`,
size 3607720 B, mtime 2027-01-02 08:32:50 UTC.
