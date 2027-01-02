# PI turn bench baseline (oir-219) — 1.6.0 (main) & 1.12.0 (secondary)

Host: baihu (Linux x86_64, shared host). Runtime: node v24.24.0, bun 1.3.14.
Bench: `docs/design/oir-219/bench/pi-turn.ts` (same mock SSE test set as
code-slim-199 `turn.ts`; text / tool / long_history, provider request assertions
1 / 3 / 1, one excluded warm-up rep + `TURN_N=5` timed reps per scenario).
PI packages unpacked via `npm pack` under `$HOME/.oir/relay/oir/deps/pi-1.6.0`
and `.../pi-1.12.0` (no global install); runner is node (bun crashes on PI).

## Commands

```bash
# main口径: PI 1.6.0 (matches Jun Mac)
PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/pi-turn.ts
# secondary口径: PI 1.12.0
PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js \
  TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/pi-turn.ts
```

## PI 1.6.0 — raw output (verbatim)

- Date/time (UTC): start 2027-01-02T06:43:03Z, end 2027-01-02T06:44:16Z.
- Load average: start `8.61 4.37 3.69`, end `9.07 5.63 4.20`.
- Command: `PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/pi-turn.ts`

```
TURN scenario=text median_ms=657.01 n=5 runs_ms=639.27,650.73,657.01,659.59,681.80
TURN scenario=tool median_ms=708.32 n=5 runs_ms=733.31,708.32,686.44,702.51,711.27
TURN scenario=long_history median_ms=634.37 n=5 runs_ms=645.36,633.76,653.52,634.37,602.18
TURN_DONE binary=cli.js run_with=node n=5
```

| scenario | median_ms | runs_ms (n=5) |
|---|---|---|
| text | 657.01 | 639.27, 650.73, 657.01, 659.59, 681.80 |
| tool | 708.32 | 733.31, 708.32, 686.44, 702.51, 711.27 |
| long_history (timed 16th turn) | 634.37 | 645.36, 633.76, 653.52, 634.37, 602.18 |

## PI 1.12.0 (secondary口径) — raw output (verbatim)

- Date/time (UTC): start 2027-01-02T06:44:16Z, end 2027-01-02T06:45:25Z.
- Load average: start `9.07 5.63 4.20`, end `6.80 5.53 4.25`.
- Command: `PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.12.0/package/dist/bundle/cli.js TURN_N=5 TURN_TIMEOUT_MS=30000 bun docs/design/oir-219/bench/pi-turn.ts`

```
TURN scenario=text median_ms=625.91 n=5 runs_ms=625.91,669.52,622.40,675.15,623.59
TURN scenario=tool median_ms=677.36 n=5 runs_ms=700.07,700.62,677.36,658.52,632.30
TURN scenario=long_history median_ms=655.05 n=5 runs_ms=601.50,655.05,671.72,711.98,635.85
TURN_DONE binary=cli.js run_with=node n=5
```

| scenario | median_ms | runs_ms (n=5) |
|---|---|---|
| text | 625.91 | 625.91, 669.52, 622.40, 675.15, 623.59 |
| tool | 677.36 | 700.07, 700.62, 677.36, 658.52, 632.30 |
| long_history (timed 16th turn) | 655.05 | 601.50, 655.05, 671.72, 711.98, 635.85 |

## Notes

- Both versions passed the same provider request-count assertions: text=1,
  tool=3, long_history timed turn=1.
- 1.6.0 is the main口径 (matches Jun Mac) and is recorded above; 1.12.0 is the
  secondary口径, measured back-to-back on the same host/load window.
- All three medians sit in the ~625–710 ms range: dominated by cold node process
  startup (~0.6 s); PI has no daemon, so `long_history` loads the session file
  from disk in a cold process on the timed 16th turn too.
- Numbers are only comparable within the same host/load/adapter; cross-
  implementation absolute ms vs oir's release binary are 不可比 (see
  `pi-discovery.md` §6 口径差表).
