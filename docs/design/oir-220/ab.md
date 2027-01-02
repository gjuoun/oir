# OIR-220 same-window A/B (before vs after vs PI 1.6.0)

Measured 2027-01-02 14:56:38Z – 15:00:37Z UTC on baihu, fresh release builds of
both trees in this session, capture and turn bench run in one alternating
window. All raw lines are the unmodified output of
`docs/design/oir-220/bench/capture.ts` and
`docs/design/code-slim-199/bench/turn.ts`.

## Trees and fresh binary identities

| item | before | after |
|---|---|---|
| tree | `/var/tmp/oir-220-before-src`, export of relay/oir main `327a4309a8f90f` (pre-change, no .git) | workspace `oir-220-leg-03` = oir-220-best `123c4324305f02` (leg-01 rig + leg-02 retention landed) |
| build window (UTC) | 14:56:38Z – 14:58:14Z (1m36s) | 14:58:14Z – 14:59:50Z (1m35s) |
| build command | `RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" cargo build --release -p oir -Zbuild-std=std,panic_abort`, `CARGO_TARGET_DIR=/var/tmp/oir-220-ab-before-target`, `CARGO_HOME=/var/tmp/oir-220-cargo-home` (accept.sh's writable-CARGO_HOME fallback) | same env/flags with `CARGO_TARGET_DIR=/var/tmp/oir-220-ab-after-target` |
| archived binary | `/var/tmp/oir-220-ab-before-target/release/oir` | `/var/tmp/oir-220-ab-after-target/release/oir` |
| version | `oir 0.0.16` | `oir 0.0.16` |
| sha256 | `6f9a0ce9d2d84db5e84938fe29a328222e11617986a746aee0e5d2af0c49f5e5` | `05ee7f93855b6c3c49f06d3cf16fedb321b4d48c908d94f20115f141e26cb5ad` |
| size (bytes) | 3609792 | 3612544 |
| mtime (UTC) | 2027-01-02T14:58:14Z | 2027-01-02T14:59:50Z |
| newest source mtime (UTC) | 2027-01-02T08:50:04Z (`apps/oir/src/kernel/store/template.rs`, `client/daemon/spawn.rs`, `client/daemon/spawn_cmd.rs`) | 2027-01-02T14:55:01Z (`apps/oir/src/tools/output.rs`, `tools/mod.rs`, `kernel/turn/tool_calls.rs`) |
| binary newer than newest source | yes | yes |
| equals leg-01/leg-02 recorded binary | yes — leg-01 recorded `6f9a0ce9...` / 3609792 (before.md) | yes — leg-02 recorded `05ee7f93...` / 3612544 (retention.md / leg-02 map) |

Notes: the host cargo fork ignores `CARGO_TARGET_DIR` and wrote
`<tree>/target/release/oir`; the build helper copied the newest candidate to
`$CARGO_TARGET_DIR/release/oir` (same recipe as `bench/accept.sh`). Both
trees produced the exact same sha256/size as the leg-01 (before) and leg-02
(after) binaries despite different checkout paths — the build is
bit-reproducible on this host and embeds no checkout path. Host load
during builds: 7.69 -> 10.18 (1m).

## Same-window capture passes (alternating)

| pass | UTC | load (1m 5m 15m) at start | binary / runner | rc |
|---|---|---|---|---|
| before1 | 14:59:58 | 9.08 9.12 9.66 | `/var/tmp/oir-220-ab-before-target/release/oir` | 0 |
| after1 | 14:59:58 | 9.08 9.12 9.66 | `/var/tmp/oir-220-ab-after-target/release/oir` | 0 |
| pi1 | 14:59:59 – 15:00:07 | 9.08 9.12 9.66 -> 8.61 9.02 9.62 | PI 1.6.0 `/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js` via node | 0 |
| after2 | 15:00:07 | 8.61 9.02 9.62 | after binary | 0 |
| before2 | 15:00:07 – 15:00:08 | 8.61 9.02 9.62 | before binary | 0 |

Raw `CAPTURE_TOTAL` lines (all sides, scenarios, both passes):

```
before1 CAPTURE_TOTAL side=oir scenario=text turns=8 reqs=8 total_bytes=65460 first_req_bytes=5827 last_req_bytes=10538 slope_bytes_per_turn=673.00 first_to_last_delta=4711 est_tokens=16365 slope_est_tokens_per_turn=168.25
before1 CAPTURE_TOTAL side=oir scenario=tool turns=4 reqs=8 total_bytes=848532 first_req_bytes=5827 last_req_bytes=156691 slope_bytes_per_turn=50288.00 first_to_last_delta=150864 est_tokens=212133 slope_est_tokens_per_turn=12572.00
after1  CAPTURE_TOTAL side=oir scenario=text turns=8 reqs=8 total_bytes=65460 first_req_bytes=5827 last_req_bytes=10538 slope_bytes_per_turn=673.00 first_to_last_delta=4711 est_tokens=16365 slope_est_tokens_per_turn=168.25
after1  CAPTURE_TOTAL side=oir scenario=tool turns=4 reqs=8 total_bytes=112200 first_req_bytes=5827 last_req_bytes=18629 slope_bytes_per_turn=4267.30 first_to_last_delta=12802 est_tokens=28050 slope_est_tokens_per_turn=1066.83
pi1     CAPTURE_TOTAL side=pi scenario=text turns=8 reqs=8 total_bytes=63752 first_req_bytes=5526 last_req_bytes=10412 slope_bytes_per_turn=698.00 first_to_last_delta=4886 est_tokens=15938 slope_est_tokens_per_turn=174.50
pi1     CAPTURE_TOTAL side=pi scenario=tool turns=4 reqs=8 total_bytes=882680 first_req_bytes=5526 last_req_bytes=163263 slope_bytes_per_turn=52579.00 first_to_last_delta=157737 est_tokens=220670 slope_est_tokens_per_turn=13144.75
after2  CAPTURE_TOTAL side=oir scenario=text turns=8 reqs=8 total_bytes=65460 first_req_bytes=5827 last_req_bytes=10538 slope_bytes_per_turn=673.00 first_to_last_delta=4711 est_tokens=16365 slope_est_tokens_per_turn=168.25
after2  CAPTURE_TOTAL side=oir scenario=tool turns=4 reqs=8 total_bytes=112200 first_req_bytes=5827 last_req_bytes=18629 slope_bytes_per_turn=4267.30 first_to_last_delta=12802 est_tokens=28050 slope_est_tokens_per_turn=1066.83
before2 CAPTURE_TOTAL side=oir scenario=text turns=8 reqs=8 total_bytes=65460 first_req_bytes=5827 last_req_bytes=10538 slope_bytes_per_turn=673.00 first_to_last_delta=4711 est_tokens=16365 slope_est_tokens_per_turn=168.25
before2 CAPTURE_TOTAL side=oir scenario=tool turns=4 reqs=8 total_bytes=848532 first_req_bytes=5827 last_req_bytes=156691 slope_bytes_per_turn=50288.00 first_to_last_delta=150864 est_tokens=212133 slope_est_tokens_per_turn=12572.00
```

Reproduction of the earlier legs' totals in the same window:

| check | expected | before1 / before2 | after1 / after2 | result |
|---|---|---|---|---|
| before text | 65460 (leg-01) | 65460 / 65460 | — | reproduced |
| before tool | 848532 (leg-01) | 848532 / 848532 | — | reproduced |
| after text | 65460 (leg-02) | — | 65460 / 65460 | reproduced |
| after tool | 112200 (leg-02) | — | 112200 / 112200 | reproduced |

Byte determinism: `diff` of the raw `CAPTURE` lines of before1 vs before2 is
empty (`BEFORE_IDENTICAL`), and of after1 vs after2 is empty
(`AFTER_IDENTICAL`) — all 16 + 16 request lines byte-identical between passes.

PI 1.6.0 drift guard (same window): text 63,752 and tool 882,680, combined
946,432 — byte-identical to the PI 1.6.0 numbers in `before.md` (14:10Z window),
so the PI runner/fixture did not drift. PI system/tools: all 16 requests share
`system_chars=2226` / `system_sha256=d3171ea104e9a14719e98318c107f5ac1ea0cec4a3a69a7185c9b815fc94d0d6`,
`tools_chars=2841` / `tools_sha256=98d02b1aa0893b1bcf902471a8652b6064923217c40272cee3f3f41f6aa79482`.

## Per-turn request bytes

Text scenario (turns 1..8, 1 request each): before and after are byte-identical
to the leg-01 table in `before.md` (every turn delta = 0):

| turn | req_bytes (before = after) | messages_chars | delta |
|---:|---:|---:|---:|
| 1 | 5827 | 5167 | 0 |
| 2 | 6500 | 5840 | 0 |
| 3 | 7173 | 6513 | 0 |
| 4 | 7846 | 7186 | 0 |
| 5 | 8519 | 7859 | 0 |
| 6 | 9192 | 8532 | 0 |
| 7 | 9865 | 9205 | 0 |
| 8 | 10538 | 9878 | 0 |

Tool scenario (turns 1..4, 2 requests each); before rows are identical to
`before.md` (`CAPTURE side=oir scenario=tool ...`):

| turn | req | req_bytes before | req_bytes after | delta (before - after) | messages_chars after |
|---:|---:|---:|---:|---:|---:|
| 1 | 1 | 5827 | 5827 | 0 | 5167 |
| 1 | 2 | 55442 | 9421 | 46021 | 8761 |
| 2 | 1 | 56115 | 10094 | 46021 | 9434 |
| 2 | 2 | 105730 | 13688 | 92042 | 13028 |
| 3 | 1 | 106403 | 14361 | 92042 | 13701 |
| 3 | 2 | 156018 | 17956 | 138062 | 17296 |
| 4 | 1 | 156691 | 18629 | 138062 | 17969 |
| 4 | 2 | 206306 | 22224 | 184082 | 21564 |

Per-tool-result increment (req 2 minus its turn's req 1): before 49,615 B,
after 3,594-3,595 B (the ~3.4 KB preview + note + retained path). The before /
after delta is 46,021 B on every request after the first tool result, and
compounds by 46,021 B per earlier retained result.

## Slopes and totals (before / after / PI)

| scenario | metric | before (same window) | after (same window) | PI 1.6.0 (same window) | PI handoff fixed baseline |
|---|---|---:|---:|---:|---:|
| text | total bytes | 65,460 | 65,460 | 63,752 | 68,644 |
| text | slope B/turn | 673.00 | 673.00 | 698.00 | 699 |
| text | first req / last req | 5,827 / 10,538 | 5,827 / 10,538 | 5,526 / 10,412 | (implied 6,134) |
| text | est tokens (bytes/4) | 16,365 | 16,365 | 15,938 | 17,161 |
| text | slope est tokens/turn | 168.25 | 168.25 | 174.50 | 174.75 |
| tool | total bytes | 848,532 | 112,200 | 882,680 | 892,404 |
| tool | slope B/turn | 50,288.00 | 4,267.30 | 52,579.00 | ~52,840 |
| tool | first req / last req | 5,827 / 156,691 | 5,827 / 18,629 | 5,526 / 163,263 | 5,958 / 164,478 |
| tool | est tokens (bytes/4) | 212,133 | 28,050 | 220,670 | 223,101 |
| tool | slope est tokens/turn | 12,572.00 | 1,066.83 | 13,144.75 | ~13,210 |
| combined | total bytes | 913,992 | 177,660 | 946,432 | 961,048 |
| combined | est tokens (bytes/4) | 228,498 | 44,415 | 236,608 | 240,262 |

Before -> after delta: combined 913,992 -> 177,660 = -736,332 B (-80.56%).
Per scenario: text 65,460 -> 65,460 (0 B, 0.00%, unchanged by design — the
retention projection only touches `tool_result` payloads > 4096 B and no text
turn produces one); tool 848,532 -> 112,200 = -736,332 B (-86.78%).

## Verdict against the milestone line

- Combined after = text_after + tool_after = 65,460 + 112,200 = **177,660 B**.
- PI baseline for the milestone judgment = fixed handoff baseline
  **961,048 B** (68,644 + 892,404).
- Net win = 100 * (1 - 177,660 / 961,048) = **81.51%** (81.5139%).
- 5% line = floor(0.95 * 961,048) = **912,995 B**: after 177,660 <= 912,995
  -> **HIT** (margin 735,335 B). Before in the same window: 913,992 > 912,995
  -> MISS by 997 B (4.90%), matching `before.md`.
- Single-scenario ceilings: text 65,460 <= 68,644 -> **PASS** (-3,184 B,
  -4.64% vs PI baseline text); tool 112,200 <= 892,404 -> **PASS**
  (-780,204 B, -87.43% vs PI baseline tool).
- Same-window PI drift note: PI 1.6.0 combined 946,432 B is 14,616 B (-1.52%)
  below the fixed handoff baseline (text -4,892 / -7.13%, tool -9,724 /
  -1.09%; itemized in `before.md`). Against the same-window PI measurement,
  after is 100 * (1 - 177,660 / 946,432) = **81.23%** (5% line
  floor(0.95 * 946,432) = 899,110 -> HIT by 721,450 B). The milestone verdict
  above uses the fixed handoff baseline as briefed; both readings hit the 5%
  line.

## Same-window turn bench A/B (non-regression vs noise)

`OIR_BIN=<binary> TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts`, run
alternating before, after, after, before twice (8 runs total), 15:00:13Z –
15:00:37Z, host load 8.40 -> 8.77 (1m; 15m ~9.6), with per-run spikes to
80-110 ms on both sides.

| run | binary | start UTC | load (1m) | text median ms | tool median ms | long_history median ms |
|---|---|---|---:|---:|---:|---:|
| before1 | before | 15:00:13 | 8.40 | 23.74 | 32.81 | 8.23 |
| after1 | after | 15:00:14 | 8.40 | 28.97 | 66.76 | 7.58 |
| after2 | after | 15:00:16 | 8.40 | 25.73 | 33.15 | 7.52 |
| before2 | before | 15:00:18 | 8.77 | 35.18 | 27.12 | 10.40 |
| before3 | before | 15:00:27 | 8.97 | 42.16 | 48.54 | 8.24 |
| after3 | after | 15:00:29 | 8.97 | 35.63 | 45.49 | 13.54 |
| after4 | after | 15:00:32 | 8.73 | 35.35 | 38.11 | 8.93 |
| before4 | before | 15:00:34 | 8.73 | 46.97 | 40.11 | 11.51 |

Summary (median of the four run medians, and range):

| scenario | before medians (4 runs) | before median-of-medians | after medians (4 runs) | after median-of-medians | delta (after - before) |
|---|---|---:|---|---:|---:|
| text | 23.74, 35.18, 42.16, 46.97 | 38.67 | 28.97, 25.73, 35.63, 35.35 | 32.16 | -6.51 ms |
| tool | 32.81, 27.12, 48.54, 40.11 | 36.46 | 66.76, 33.15, 45.49, 38.11 | 41.80 | +5.34 ms |
| long_history | 8.23, 10.40, 8.24, 11.51 | 9.32 | 7.58, 7.52, 13.54, 8.93 | 8.26 | -1.06 ms |

Reading: run-to-run spread is large (each run takes 5 reps; individual
`runs_ms` contain 65-110 ms spikes on both binaries, e.g. before2 tool
81.47, before4 text 85.09, after3 long_history 87.99, after4 text 109.80), so
medians vary by +-30% between runs of the same binary. text and long_history
medians are lower for after; tool shows +5.34 ms (+14.6%) on the
median-of-medians, but that is driven by the single after1 outlier run
(tool 66.76, not reproduced: after2 33.15, after3 45.49, after4 38.11) and by
before4 being the low one (40.11 vs 27.12-48.54); the before/after tool
ranges overlap heavily. No consistent regression signal above noise was
observed; the honest reading is "within noise, with a noisy tool-scenario
spread". Raw `TURN` lines (every run also ended with
`TURN_DONE binary=release/oir n=5`):

```
before1 TURN scenario=text median_ms=23.74 n=5 runs_ms=29.85,23.74,22.77,69.10,20.44
before1 TURN scenario=tool median_ms=32.81 n=5 runs_ms=32.05,32.81,80.12,26.78,37.65
before1 TURN scenario=long_history median_ms=8.23 n=5 runs_ms=10.32,6.67,9.64,6.33,8.23
after1  TURN scenario=text median_ms=28.97 n=5 runs_ms=22.91,28.97,25.86,69.31,31.74
after1  TURN scenario=tool median_ms=66.76 n=5 runs_ms=39.28,26.72,73.84,66.76,67.15
after1  TURN scenario=long_history median_ms=7.58 n=5 runs_ms=7.58,17.99,7.24,7.41,8.04
after2  TURN scenario=text median_ms=25.73 n=5 runs_ms=25.43,78.95,27.84,25.73,25.26
after2  TURN scenario=tool median_ms=33.15 n=5 runs_ms=41.36,33.15,24.25,66.81,26.86
after2  TURN scenario=long_history median_ms=7.52 n=5 runs_ms=7.43,7.52,6.67,12.72,8.17
before2 TURN scenario=text median_ms=35.18 n=5 runs_ms=35.18,25.35,28.77,65.47,40.34
before2 TURN scenario=tool median_ms=27.12 n=5 runs_ms=23.87,81.47,24.17,27.12,38.08
before2 TURN scenario=long_history median_ms=10.40 n=5 runs_ms=7.80,15.61,10.40,8.87,12.22
before3 TURN scenario=text median_ms=42.16 n=5 runs_ms=42.16,78.90,40.74,42.39,32.73
before3 TURN scenario=tool median_ms=48.54 n=5 runs_ms=36.44,39.02,48.54,80.33,92.71
before3 TURN scenario=long_history median_ms=8.24 n=5 runs_ms=6.92,7.94,8.24,8.71,12.06
after3  TURN scenario=text median_ms=35.63 n=5 runs_ms=104.72,104.47,35.63,31.73,28.02
after3  TURN scenario=tool median_ms=45.49 n=5 runs_ms=43.66,53.35,45.49,24.55,73.21
after3  TURN scenario=long_history median_ms=13.54 n=5 runs_ms=12.74,12.70,87.99,13.67,13.54
after4  TURN scenario=text median_ms=35.35 n=5 runs_ms=43.64,109.80,29.16,30.95,35.35
after4  TURN scenario=tool median_ms=38.11 n=5 runs_ms=38.11,29.25,78.47,38.79,32.50
after4  TURN scenario=long_history median_ms=8.93 n=5 runs_ms=12.23,8.93,9.15,5.93,7.06
before4 TURN scenario=text median_ms=46.97 n=5 runs_ms=78.84,46.97,45.21,34.90,85.09
before4 TURN scenario=tool median_ms=40.11 n=5 runs_ms=40.11,32.39,87.33,39.01,44.89
before4 TURN scenario=long_history median_ms=11.51 n=5 runs_ms=6.97,51.08,11.51,11.72,7.10
```

## Notes on this leg's bench-script fixes (reviewer should-fix items)

- `docs/design/oir-220/bench/capture.ts`: top-level errors now print
  `CAPTURE_FAIL <reason>` and exit 1 (validation failures use a `fail()`
  helper; the run loop is wrapped in `try/catch` printing `CAPTURE_FAIL` and
  setting exit code 1, with the server still stopped in `finally`).
- `docs/design/oir-220/bench/accept.sh`: temp logs are created with
  `var="$(mktemp)"; TMPFILES+=("$var")` in the parent shell (previously the
  `newtmp()` subshell appended to a copy of `TMPFILES`, so the EXIT trap
  never removed the mktemp logs).
- `docs/design/oir-220/before.md`: `MAX_RESPONSE_CHARS = MAX_OUTPUT - 1024 =
  48,976` (was 49,000); `bench/README.md` already had 48_976 and
  `retention.md` 48,976.

## Reproduce

```bash
# fresh binary (per tree, accept.sh recipe: writable CARGO_HOME fallback)
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"
export OIR220_CARGO_HOME=/var/tmp/oir-220-cargo-home
# then in each tree: CARGO_TARGET_DIR=/var/tmp/oir-220-ab-<side>-target cargo build --release -p oir -Zbuild-std=std,panic_abort
# copy the newest $CARGO_HOME/targets/<basename PWD>-*/release/oir to $CARGO_TARGET_DIR/release/oir

cd <workspace>
OIR_BIN=/var/tmp/oir-220-ab-before-target/release/oir SIDE=oir SCENARIO=all bun docs/design/oir-220/bench/capture.ts
OIR_BIN=/var/tmp/oir-220-ab-after-target/release/oir  SIDE=oir SCENARIO=all bun docs/design/oir-220/bench/capture.ts
SIDE=pi PI_BIN=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js bun docs/design/oir-220/bench/capture.ts
OIR_BIN=/var/tmp/oir-220-ab-after-target/release/oir  SIDE=oir SCENARIO=all bun docs/design/oir-220/bench/capture.ts
OIR_BIN=/var/tmp/oir-220-ab-before-target/release/oir SIDE=oir SCENARIO=all bun docs/design/oir-220/bench/capture.ts

OIR_BIN=/var/tmp/oir-220-ab-before-target/release/oir TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
OIR_BIN=/var/tmp/oir-220-ab-after-target/release/oir  TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
```

System/tools hash equality evidence: all 16 oir requests of both before and
after (and both passes) carry `system_role=system system_chars=4826`
`system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a`,
`tools_chars=527`,
`tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57`
— identical to `bench/system-baseline.json`. Limitations of the mock capture
(fixed replies, no real re-read) and the Mac/real-model retest item are in
`net-accounting.md`.
