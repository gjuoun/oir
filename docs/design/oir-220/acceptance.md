# OIR-220 final acceptance record (leg-04)

Date (UTC): 2027-01-02. Tree under test: workspace
`/home/jun/.layerfs/home/sandbox/host/workspaces/oir-220-leg-04`
(branch `oir-220-leg-04` forked from oir-220-best head `12a7ccdd918247`,
i.e. leg-01 capture rig + leg-02 retention + leg-03 A/B docs, plus this
leg's Part A should-fix code/doc changes). Host: baihu (Linux x86_64, 36
cores, shared host). Runtime: rustc 1.100.0, bun 1.3.14, node v24.24.0,
headless Chrome/Chromium 161.0.8219.4.

Log label lines (required, machine-read):

```
accept_default_log=/var/tmp/oir-220-accept-default.log
accept_strict_log=/var/tmp/oir-220-accept-strict.log
e2e_log=/var/tmp/oir-220-e2e-attempt3.log
e2e_log_dir=/var/tmp/oir-220-e2e-logs4
e2e_failed_attempt_logs=/var/tmp/oir-220-e2e.log /var/tmp/oir-220-e2e-rerun.log
panel_rerun_log=/var/tmp/oir-220-e2e-panel-rerun.log
retain_test_log=/var/tmp/oir-220-retain-test.log
```

## 0. Date / load

| point | UTC | uptime load average (1m / 5m / 15m) |
|---|---|---|
| accept.sh default start | 2027-01-02T15:22:22Z | 5.50, 5.57, 6.60 |
| accept.sh default end | 2027-01-02T15:25:51Z | 4.19, 5.01, 6.17 |
| accept.sh STRICT start | 2027-01-02T15:25:51Z | 4.19, 5.01, 6.17 |
| accept.sh STRICT end | 2027-01-02T15:28:16Z | 5.72, 5.46, 6.18 |
| scripts/e2e.sh attempt 1 start | 2027-01-02T15:28:20Z | 5.58, 5.43, 6.17 |
| scripts/e2e.sh attempt 1 end (FAIL panel-e2e) | 2027-01-02T15:33:32Z | 3.60, 5.38, 6.10 |
| isolated `--stage panel-e2e` start | 2027-01-02T15:33:50Z | 3.10, 5.18, 6.02 |
| isolated `--stage panel-e2e` end (ok) | 2027-01-02T15:34:09Z | 2.30, 4.86, 5.90 |
| scripts/e2e.sh attempt 2 start | 2027-01-02T15:34:12Z | 2.12, 4.78, 5.87 |
| scripts/e2e.sh attempt 2 end (FAIL panel-e2e) | 2027-01-02T15:36:55Z | 0.91, 3.23, 5.11 |
| scripts/e2e.sh attempt 3 start | 2027-01-02T15:37:24Z | 0.89, 3.01, 4.97 |
| scripts/e2e.sh attempt 3 end (E2E_ALL_OK) | 2027-01-02T15:40:06Z | 2.57, 2.93, 4.64 |

Heavy steps ran serially; load stayed well below 30/80 for the whole run
(the earlier clippy-fix failure at 15:14-15:21Z had load 4.20 -> 5.72 as
well).

## 1. Final binary identity + freshness

The final tree includes the Part A `apps/oir/src/kernel/retain.rs`
`materialize` fix (metadata length check + atomic temp-file rename), so the
binary sha256 differs from `ab.md`'s after binary (`05ee7f93...`,
3612544 B, leg-02/leg-03 tree). Capture bytes are unchanged.

| field | value |
|---|---|
| version | `oir 0.0.16` |
| sha256 | `3c7d0e885973834f68bf6abc266ad58ca1c93397391e89b8cd21f548648615fc` |
| size | 3612928 bytes |
| mtime (UTC) | 2027-01-02T15:25:52Z (STRICT rebuild); default rebuild 2027-01-02T15:23:16Z, same sha256/size |
| newest source mtime (UTC) | 2027-01-02T15:22:01Z (`apps/oir/src/kernel/retain.rs`) |
| binary newer than newest source | yes (+231 s STRICT build, +75 s default build) |
| archived copy | `/var/tmp/oir-220-target-oir-220-leg-04/release/oir` (same sha256, 3612928 B, mtime 15:25:52Z) |
| build source | workspace `./target/release/oir` (host cargo fork ignores `CARGO_TARGET_DIR`; `accept.sh` copies it to `$CARGO_TARGET_DIR/release/oir`) |

Both accept rebuilds produced the identical sha256/size (bit-reproducible
on this host), and `--version` prints `oir 0.0.16`. The binary served
`scripts/e2e.sh` (gate, sdk-contract, bench) as `OIR_BIN`; panel-e2e
self-builds the `--features ui` debug binary from the same tree.

Freshness fingerprint lines from the two accept runs (raw):

```
OIR220_BIN path=/home/jun/.layerfs/home/sandbox/host/workspaces/oir-220-leg-04/target/release/oir sha256=3c7d0e885973834f68bf6abc266ad58ca1c93397391e89b8cd21f548648615fc size=3612928 mtime=2027-01-02T15:23:16Z newest_source_mtime=2027-01-02T15:22:01Z newest_source=apps/oir/src/kernel/retain.rs
OIR220_BIN path=/home/jun/.layerfs/home/sandbox/host/workspaces/oir-220-leg-04/target/release/oir sha256=3c7d0e885973834f68bf6abc266ad58ca1c93397391e89b8cd21f548648615fc size=3612928 mtime=2027-01-02T15:25:52Z newest_source_mtime=2027-01-02T15:22:01Z newest_source=apps/oir/src/kernel/retain.rs
```

## 2. Milestone verify: `accept.sh` default + `STRICT_TARGET=1` (both exit 0)

Commands (verbatim, run from the workspace root):

```bash
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
export CARGO_TARGET_DIR=/var/tmp/oir-220-target-$(basename "$PWD")
export OIR220_CARGO_HOME=/var/tmp/oir-220-cargo-home   # writable CARGO_HOME fallback
ln -sfn /home/jun/.oir/relay/oir/deps/root/node_modules node_modules
bash docs/design/oir-220/bench/accept.sh
STRICT_TARGET=1 bash docs/design/oir-220/bench/accept.sh
```

- default: exit 0, `OIR220_ACCEPT_OK`, log `/var/tmp/oir-220-accept-default.log`
- STRICT: exit 0, `OIR220_ACCEPT_OK`, log `/var/tmp/oir-220-accept-strict.log`
- (the first attempt at 15:14-15:21Z failed clippy on a new expression in
  `retain.rs` — `map(...).unwrap_or(false)` on a `Result`; fixed to
  `is_ok_and` and both runs re-executed on the final tree, above.)

Raw key lines, default run:

```
OIR220_ACCEPT_START root=/home/jun/.layerfs/home/sandbox/host/workspaces/oir-220-leg-04 target_dir=/var/tmp/oir-220-target-oir-220-leg-04 cargo_home=/var/tmp/oir-220-cargo-home
== build ==
ok build
  build:     Finished `release` profile [optimized] target(s) in 1m 40s
OIR220_CAPTURE_TOTALS text_total=65460 tool_total=112200
OIR220_BASELINE system_chars=4826 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_chars=527 tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
OIR220_SYSTEM_SHA_MATCH=yes requests=16 chars=4826 sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a
OIR220_TOOLS_SHA_MATCH=yes requests=16 chars=527 sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
ok OIR220_TEXT_CEILING text_total=65460 <= 68644
ok OIR220_TOOL_CEILING tool_total=112200 <= 892404
== gate (scripts/check.sh, default 10 stages) ==
== fmt ==
ok fmt
== clippy ==
ok clippy
== test ==
  temp HOME: /tmp/tmp.2gk5hjsRO1
ok test: 654 passed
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
ok lines300: 573 files, max 300 lines
== boundary ==
ok boundary
== panel ==
ok panel
gate ok
ok OIR220_GATE exit=0 gate ok
== turn bench (code-slim-199/bench/turn.ts) ==
TURN scenario=text median_ms=22.14 n=5 runs_ms=36.87,21.88,22.14,73.54,21.08
TURN scenario=tool median_ms=23.46 n=5 runs_ms=33.02,23.46,22.87,23.28,71.27
TURN scenario=long_history median_ms=7.14 n=5 runs_ms=7.14,6.28,7.19,6.04,12.93
TURN_DONE binary=release/oir n=5
ok OIR220_TURN_BENCH three scenario lines + TURN_DONE
OIR220_COMBINED=177660 OIR220_NET_WIN_PCT=81.51 OIR220_TARGET_HIT=yes
OIR220_ACCEPT_OK
EXIT_DEFAULT=0
```

Raw tail, STRICT run (same capture/hash/gate lines; distinct rebuild mtime and
turn-bench numbers):

```
OIR220_BIN path=/home/jun/.layerfs/home/sandbox/host/workspaces/oir-220-leg-04/target/release/oir sha256=3c7d0e885973834f68bf6abc266ad58ca1c93397391e89b8cd21f548648615fc size=3612928 mtime=2027-01-02T15:25:52Z newest_source_mtime=2027-01-02T15:22:01Z newest_source=apps/oir/src/kernel/retain.rs
OIR220_CAPTURE_TOTALS text_total=65460 tool_total=112200
OIR220_SYSTEM_SHA_MATCH=yes requests=16 chars=4826 sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a
OIR220_TOOLS_SHA_MATCH=yes requests=16 chars=527 sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
ok OIR220_TEXT_CEILING text_total=65460 <= 68644
ok OIR220_TOOL_CEILING tool_total=112200 <= 892404
ok test: 654 passed
gate ok
ok OIR220_GATE exit=0 gate ok
TURN scenario=text median_ms=27.15 n=5 runs_ms=29.48,25.60,22.19,130.77,27.15
TURN scenario=tool median_ms=38.93 n=5 runs_ms=20.02,24.13,72.78,41.79,38.93
TURN scenario=long_history median_ms=7.91 n=5 runs_ms=51.61,6.61,7.95,7.91,7.66
TURN_DONE binary=release/oir n=5
ok OIR220_TURN_BENCH three scenario lines + TURN_DONE
OIR220_COMBINED=177660 OIR220_NET_WIN_PCT=81.51 OIR220_TARGET_HIT=yes
OIR220_ACCEPT_OK
EXIT_STRICT=0
```

## 3. Full e2e suite: `bash scripts/e2e.sh` (default stages gate sdk-contract panel-e2e bench)

Command (verbatim; same PATH/CARGO_TARGET_DIR/CARGO_HOME as accept, `OIR_BIN`
pinned to the accepted release binary, read-only `scripts/e2e.sh` unmodified):

```bash
OIR_BIN=/var/tmp/oir-220-target-oir-220-leg-04/release/oir \
OIR_E2E_LOG_DIR=/var/tmp/oir-220-e2e-logs4 bash scripts/e2e.sh
```

Outcome: **attempt 3 exited 0 with `E2E_ALL_OK`** (15:37:24Z -> 15:40:06Z,
log `/var/tmp/oir-220-e2e-attempt3.log`, stage logs
`/var/tmp/oir-220-e2e-logs4/{gate,sdk-contract,panel-e2e,bench}.log`):

```
== gate ==
  temp HOME: /tmp/tmp.2YP3AjYWuz
ok gate
  log: /var/tmp/oir-220-e2e-logs4/gate.log
== sdk-contract ==
  temp HOME: /tmp/tmp.e96cwl4kEn
ok sdk-contract
  log: /var/tmp/oir-220-e2e-logs4/sdk-contract.log
== panel-e2e ==
  temp HOME: /tmp/tmp.lQyY1QhRbb
ok panel-e2e
  log: /var/tmp/oir-220-e2e-logs4/panel-e2e.log
== bench ==
  temp HOME: /tmp/tmp.ODyOf7TuZJ
ok bench
  log: /var/tmp/oir-220-e2e-logs4/bench.log
E2E_ALL_OK
EXIT_E2E_ATTEMPT3=0
```

Honest flake disclosure (two earlier full attempts failed at panel-e2e; no
code, test, binary or script was changed between them and attempt 3):

- attempt 1 (15:28:20Z-15:33:32Z, load 5.58 -> 3.60, log
  `/var/tmp/oir-220-e2e.log`, stage log `/var/tmp/oir-220-e2e-logs/`):
  `ok gate`, `ok sdk-contract`, `FAIL panel-e2e`, `ok bench`,
  `E2E_FAILED` (exit 1). Failure signature in
  `panel-e2e.log`: STEP 1-8 PASS, then
  `E2E FAIL: timeout waiting for conversation sheet with seed prompt event; last=null`;
  after STEP 8 the page fired only `/api/sessions?limit=1000` and
  `/api/sessions/<id>/jobs` polling, never `/api/sessions/<id>` or
  `/events` — the CDP card click did not trigger the detail open.
- attempt 2 (15:34:12Z-15:36:55Z, load 2.12 -> 0.91, log
  `/var/tmp/oir-220-e2e-rerun.log`, stage logs
  `/var/tmp/oir-220-e2e-logs3/`): identical stage result and identical
  panel-e2e failure signature (`ok gate`, `ok sdk-contract`,
  `FAIL panel-e2e`, `ok bench`, `E2E_FAILED`).
- isolated `--stage panel-e2e` rerun (15:33:50Z-15:34:09Z, load 3.10 -> 2.30,
  log `/var/tmp/oir-220-e2e-panel-rerun.log`, stage log
  `/var/tmp/oir-220-e2e-logs2/panel-e2e.log`): all 10 steps PASS,
  `E2E PASS`, stage `ok panel-e2e`, `E2E_ALL_OK` (exit 0).
- attempt 3 then passed all four stages in one run (above).

The failing logs are preserved. The failure is not load-correlated
(attempt 2 failed at load 0.91, attempt 3 passed at 0.89) and not caused by
this leg's changes (no panel/session/daemon/events code changed; the
panel-e2e debug UI binary is built from the same tree, and the embedded UI
assets under `apps/oir/assets/ui` are unchanged). It is an intermittent
pre-existing CDP click-vs-polling race in the read-only
`apps/panel/e2e-web.mjs` step 9; a full green single run was still obtained
(attempt 3) and the panel-e2e stage was also green in isolation. Note in
acceptance: the full suite is NOT flake-free, 2/3 full attempts failed at
panel-e2e step 9.

### 3.1 gate stage (attempt 3, `/var/tmp/oir-220-e2e-logs4/gate.log`)

```
== fmt ==
ok fmt
== clippy ==
ok clippy
== test ==
  temp HOME: /tmp/tmp.NSK04myvuA
ok test: 654 passed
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
ok lines300: 573 files, max 300 lines
== boundary ==
ok boundary
== panel ==
ok panel
gate ok
```

### 3.2 sdk-contract stage (`/var/tmp/oir-220-e2e-logs4/sdk-contract.log`)

7 pass, 0 fail, 112 expect() calls against the accepted release binary as
`OIR_BIN`.

### 3.3 panel-e2e stage (`/var/tmp/oir-220-e2e-logs4/panel-e2e.log`)

```
STEP 0 build: cargo build -p oir --features ui
STEP 1 PASS build real binary with ui feature
STEP 2 PASS mock SSE provider on 127.0.0.1:37821, config written under temp config dir
STEP 3 PASS seed turn ok
STEP 4 PASS daemon running pid=1722191 at http://127.0.0.1:43623
STEP 5 PASS GET / serves panel html; sessions 401 without token / 200 with token; seed=s_ofayua
STEP 6 PASS headless chrome (HeadlessChrome/161.0.8219.4) opened panel, top bar present
STEP 7 PASS opened + Daemon dialog, hand-filled URL+token via CDP input, clicked Add & connect
STEP 8 PASS board shows seeded session card s_ofayua
STEP 9 PASS conversation sheet opened via card click; history event text present
STEP 10 PASS LIVE SSE: marker e2e-live-marker-f5221b89 arrived in open detail DOM while page stayed open (no reload/navigation)
E2E PASS
```

### 3.4 bench stage (`/var/tmp/oir-220-e2e-logs4/bench.log`)

```
using existing OIR_BIN=/var/tmp/oir-220-target-oir-220-leg-04/release/oir
TURN scenario=text median_ms=26.93 n=5 runs_ms=19.15,26.93,73.76,21.85,27.31
TURN scenario=tool median_ms=32.79 n=5 runs_ms=44.97,108.23,23.45,32.79,23.73
TURN scenario=long_history median_ms=7.16 n=5 runs_ms=5.87,7.39,7.16,6.32,83.38
TURN_DONE binary=release/oir n=5
```

## 4. Turn bench (same final binary, `TURN_N=5`)

All five timed runs of the final binary (two inside `accept.sh`, three
inside `scripts/e2e.sh` bench stage; `target/release` release binary
`3c7d0e88...`):

| run | window UTC | load at start/end (1m) | text ms | tool ms | long_history ms | n | runs_ms spikes |
|---|---|---|---:|---:|---:|---:|---|
| accept default bench | in 15:22:22-15:25:51Z | 5.50 / 4.19 | 22.14 | 23.46 | 7.14 | 5 | text 73.54, tool 71.27 |
| accept STRICT bench | in 15:25:51-15:28:16Z | 4.19 / 5.72 | 27.15 | 38.93 | 7.91 | 5 | text 130.77, long 51.61, tool 72.78 |
| e2e attempt 1 bench | in 15:28:20-15:33:32Z | 5.58 / 3.60 | 35.49 | 24.04 | 6.80 | 5 | text 94.12, tool 65.63 |
| e2e attempt 2 bench | in 15:34:12-15:36:55Z | 2.12 / 0.91 | 23.12 | 22.99 | 9.61 | 5 | tool 38.36, long 17.23 |
| e2e attempt 3 bench | in 15:37:24-15:40:06Z | 0.89 / 2.57 | 26.93 | 32.79 | 7.16 | 5 | text 73.76, tool 108.23, long 83.38 |

Median of these five run medians: text **26.93** ms, tool **24.04** ms,
long_history **7.16** ms (ranges 22.14-35.49 / 22.99-38.93 / 6.80-9.61).

Comparison with `ab.md` same-window before/after (n=5, four runs each,
median-of-medians; host load 8.4-9.0, +-30% run-to-run spread, spikes
65-110 ms):

| scenario | ab.md before | ab.md after | leg-04 final (5 runs) |
|---|---:|---:|---:|
| text | 38.67 ms | 32.16 ms | median 26.93 ms (22.14-35.49) |
| tool | 36.46 ms | 41.80 ms | median 24.04 ms (22.99-38.93) |
| long_history | 9.32 ms | 8.26 ms | median 7.16 ms (6.80-9.61) |

Honest reading: the final binary's medians sit at or below the ab.md
before/after medians and the ranges overlap the earlier +-30% spread; all
three scenarios show no degradation signal above host-load noise. The
per-run `runs_ms` contain 50-130 ms spikes on all scenarios (also seen in
ab.md), so these medians cannot support precision claims better than the
spread — statement is "non-degraded within load noise", not "faster by X".

## 5. Reachability / retention tests (final tree)

Targeted run on the final code (`cargo test -p oir --lib retain`, log
`/var/tmp/oir-220-retain-test.log`, exit 0):

```
running 7 tests
test kernel::context::tests::retain::retain_threshold_keeps_small_results_whole ... ok
test kernel::context::tests::retain::retain_materialize_rewrites_partial_file_and_keeps_complete ... ok
test kernel::agent::cache_tests::cache_resets_when_retain_ctx_switches ... ok
test kernel::agent::cache_tests::cache_matches_full_with_retain_ctx ... ok
test tools::tests::retain::tools_spill_over_cap_passes_projection_unchanged ... ok
test kernel::context::tests::retain::retain_projection_previews_and_full_text_reads_back ... ok
test kernel::context::tests::retain::retain_event_tokens_count_projected_length ... ok

test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 582 filtered out; finished in 0.01s
```

Full gate test count: `ok test: 654 passed` (652 before leg-04 + the two
new tests: `retain_materialize_rewrites_partial_file_and_keeps_complete`
and `cache_resets_when_retain_ctx_switches`), identical in accept default,
accept STRICT, e2e attempt 3 gate, and all full-e2e attempts.

Reachability assertions covered: projection preview + retained path + note,
full-text `read` paging recovers head/middle/tail markers from the retained
file, partial pre-existing retained file is repaired and read paging still
recovers all markers, complete same-length file stays untouched (mtime/bytes),
`>50 KB` tool spill passes projection unchanged, token estimate counts
projected length, and one `MessageCache` resets across ctx -> None -> ctx
switches with no stale projected path text.

## 6. Docs consistency check

Cross-checked against the final accept output:

- README first-screen: text 65,460 + tool 112,200 =
  **177,660 B** = `OIR220_COMBINED=177660`; PI fixed baseline 961,048 and
  5% line 912,995 -> `OIR220_NET_WIN_PCT=81.51`, `OIR220_TARGET_HIT=yes`;
  ceilings 68,644 / 892,404 match `ok OIR220_TEXT_CEILING` /
  `ok OIR220_TOOL_CEILING`; system 4826 / a55ee70f... and tools 527 /
  f9b16248... match `OIR220_BASELINE` and both `SHA_MATCH=yes requests=16`.
- `ab.md` / `before.md` recorded measurement numbers were not altered;
  `ab.md`'s after binary identity (05ee7f93..., 3612544 B) remains the
  leg-02/leg-03 tree record; README now points to this file for the final
  leg-04 binary identity (Part A retain.rs fix changed the binary, not the
  capture bytes).
- README now describes `acceptance.md` as present/current (previous
  "not present in this leg's tree" note removed).
- `retention.md`: `estimate_tokens_with` pointer corrected to
  `apps/oir/src/kernel/context/tokens.rs:72`; spot-checked
  `event_tokens_with` 14, `choose_cut_with` 178, `estimate_visible_with`
  260, `materialize` `retain.rs:66`, `project` `retain.rs:89`,
  `projected_len` `retain.rs:102`, append-funnel block
  `turn/tool_calls.rs:198-202` (materialize call at line 202);
  `materialize` description now states the exact-length reuse + atomic
  rewrite.
- `docs/features/areas/tools.ts` tools-codemode: "懒落盘" reworded to the
  accurate behavior — the turn funnel pre-materializes eagerly right after
  `store.append` (`turn/tool_calls.rs:198-202`), and projection-time
  `retain::materialize` is the top-up for non-funnel seeds/rebuilds
  (missing or incomplete file; write failure omits the path).
  `features:check`, `features:drift`, `features:gate`, `typecheck`,
  `guardrail` and `lint` all green in the final gate run.

## 7. Should-fix resolution

Leg-01 (3 items, resolved in leg-03 and re-verified green here):

1. `capture.ts` top-level errors print `CAPTURE_FAIL <reason>` + exit 1 —
   resolved; capture ran green inside both accept runs.
2. `accept.sh` temp logs tracked in parent-shell `TMPFILES` — resolved;
   both accept runs exit 0 with no leaked temp files.
3. `before.md` `MAX_RESPONSE_CHARS = 48,976` — resolved; docs consistent.

Leg-02 (4 items, resolved in leg-04):

1. `apps/oir/src/kernel/retain.rs` `materialize`: reused any existing
   `path.is_file()`, so a partial file from a failed/crashed write was reused
   forever — **resolved**: reuse only when `metadata` says regular file with
   `len == content.len() as u64`; otherwise rewrite the full content via a
   same-directory temp file + rename (best effort, PID-suffixed temp name,
   failure removes the temp and returns `None`). Test
   `retain_materialize_rewrites_partial_file_and_keeps_complete` pre-creates
   the deterministic `retained_path` with 1234 truncated bytes, projects,
   asserts the note still points at it, the file is the full original, `read`
   paging recovers head/middle/tail markers, and a complete same-length file
   keeps mtime/bytes. Passes.
2. `cache.rs` ctx-change reset untested — **resolved**: test
   `cache_resets_when_retain_ctx_switches` uses one `MessageCache` across
   `build_with(Some(ctx))` -> `build()` == `build_messages()` (ctx-less, no
   stale path text) -> `build_with(Some(ctx))` == `build_messages_with(Some(ctx))`.
   Passes.
3. `retention.md` pointer `estimate_tokens_with` 70 -> 72 — **resolved**
   (plus the spot-checked pointers in section 6).
4. `docs/features/areas/tools.ts` "懒落盘" wording — **resolved** as in
   section 6; feature gates/typecheck green.

No leg-01/leg-02 should-fix item remains open.

## 8. Open limitations and risks

- Retained files are never garbage-collected (same as existing
  `tool-output` spill files); cleanup is out of scope.
- The capture rig's mock provider returns fixed replies and never reads a
  retained file: all byte numbers measure request-history bytes, not
  real-model re-read behaviour. The real-model paging cost estimate and the
  Mac/real-model retest item (待 Mac/真实模型复测) remain in
  `net-accounting.md`; no real-model re-read was measured here.
- Image fields are unchanged by projection; a window returning >4 KB from
  `read` on a retained file is itself re-previewed (documented trap in
  `net-accounting.md`).
- `projected_len` assumes materialization succeeds when a context is
  present; a rare write failure can overestimate tokens by roughly the path
  length / 4.
- Pre-existing panel-e2e flake noted in section 3: 2 of 3 full
  `scripts/e2e.sh` attempts failed at panel-e2e step 9 (CDP card click did
  not open the detail sheet), while the isolated panel-e2e stage and the
  third full attempt passed all steps. Read-only `scripts/e2e.sh` /
  `apps/panel/e2e-web.mjs` were not modified.
