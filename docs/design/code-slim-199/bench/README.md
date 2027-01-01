# code-slim-199 turn bench — portable test-set document

`bench/turn.ts` is an end-to-end turn-latency bench for the `code-slim-199`
campaign. It drives the real release binary against a local mock provider and
prints per-scenario medians. Together with `scripts/score.sh` (the
repo-resident scoring script) it is the timing oracle for the campaign: wire
contract, CLI surface and timing口径 are all specified here, so the same test
set can be re-implemented on another platform or in another language.

## 1. Test set structure

Every scenario drives one-shot CLI runs of the real release binary
(`oir -p <prompt> --output-format json`) against the mock provider described
below. Scenario config is the generic one written by `turn.ts` into a fresh
temp tree: `model: "m"`, one provider `p` with `api: "openai-compatible"` and
`base_url: http://127.0.0.1:<port>/v1`, `api_key: "k"`, one working directory
containing `hello.txt` (`"hi\n"`).

| scenario | model calls | provider requests asserted | what it measures |
|---|---|---|---|
| `text` | 1 | 1 | Prompt `"hi"`; single model call, plain-text reply (`"done"`). Baseline one-turn end-to-end cost. |
| `tool` | 3 | 3 | Prompt `"read hello twice"`; multi-step tool turn: read tool call, second read tool call, final text. Exercises tool dispatch + loop round-trips. |
| `long_history` | 16 (15 untimed + 1 timed) | 1 (for the timed turn) | 15 completed setup turns in ONE session (`-s turnbench`, same temp tree, each prompt padded with 200 chars and each reply padded with 400 chars), then one timed final turn (the 16th turn, `"final question"`). |

Scenario details:

- `text`: the mock always answers with the plain-text SSE stream; the timed
  run must produce exactly 1 provider request.
- `tool`: the mock answers requests 1 and 2 with a `read` tool call
  (`{"path":"hello.txt"}`, arguments split across two SSE deltas) and request
  3 with the final text; the timed run must produce exactly 3 provider
  requests. The provider request counter is reset before the timed run.
- `long_history` caveat: the setup turns run in the same temp tree and may
  leave a daemon warm for that temporary HOME, so the timed long-history turn
  can hit a warm-daemon path that `text`/`tool` (fresh HOME per rep) do not.
  `long_history` is reported (TURN_LONG) but excluded from the perf geomean.

### Mock provider (wire contract)

- Local `Bun.serve` on `127.0.0.1` with port `0` (ephemeral, loopback only;
  no network access).
- OpenAI-compatible completions wire over HTTP: the server consumes every
  request body, increments a request counter, and replies `200` with
  `content-type: text/event-stream`.
- Stream format: `data: <json>\n\n` SSE chunks terminated by `data: [DONE]\n\n`.
  - Text reply: a `choices[0].delta.content` chunk, a `finish_reason: "stop"`
    chunk (empty delta), then a usage-only chunk (`choices: []`,
    `usage: {prompt_tokens: 3, completion_tokens: 2}`).
  - Tool call: `choices[0].delta.tool_calls[0]` with `index: 0`, `id`,
    `type: "function"`, `function.name` and the first half of the
    JSON-stringified arguments, a second delta carrying the remaining
    arguments, a `finish_reason: "tool_calls"` chunk, then a usage-only chunk.
- The handshake/streaming format is the oracle contract: a re-implementation
  must emit the same chunk shapes and receive exactly the asserted number of
  requests per timed run.

### Timing口径

- Every rep spawns the real release binary one-shot
  (`oir -p <prompt> --output-format json`) and is measured with a monotonic
  timer from `spawn` to `process exit` (the timer is read after the process
  has exited and its stdout/stderr have been drained).
- The measured interval therefore covers **process start + config load +
  session open + turn + exit**. It is **NOT** a pure in-process turn.
- Per rep: fresh temp dir with a temp HOME, `OIR_CONFIG_DIR` (the config dir
  holding `config.json`) and a work dir; the process env sets
  `HOME=<temp dir>`, `OIR_CONFIG_DIR=<temp cfg>`, `COLUMNS=80`, stdin ignored.
- One warm-up rep per scenario runs first and is excluded from the median.
- `long_history` setup turns (15) are untimed; only the final 16th turn is
  timed.
- Daemon cleanup (`oir serve stop`) runs after the timed run returns and is
  untimed.
- Build time is excluded (the bench only runs an existing release binary).
- Reported metric is the median over `TURN_N` timed reps.
- A timed run that exits non-zero (or is killed at `TURN_TIMEOUT_MS`) aborts
  the bench with an error.

## 2. How to run

### Build

A release binary must exist before running the bench. The campaign build is:

```bash
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Zlocation-detail=none"
cargo build --release -p oir -Zbuild-std=std,panic_abort
```

- `RUSTC_BOOTSTRAP=1` is required because `Cargo.toml` opts into the unstable
  `panic-immediate-abort` profile key (and the `-Z` flags).
- `-Zbuild-std=std,panic_abort` needs the `rust-src` component
  (`rust-toolchain.toml` pins channel `1.100.0`, profile minimal, components
  `clippy`, `rustfmt`, `rust-src`; `Cargo.toml` uses edition 2024).
- The release profile is `opt-level = "z"`, `lto = "fat"`,
  `codegen-units = 1`, `panic = "immediate-abort"`, `strip = true`.

### turn.ts

```bash
OIR_BIN=/path/to/release/oir bun docs/design/code-slim-199/bench/turn.ts
```

- Binary resolution order: env `OIR_BIN` > `$CARGO_TARGET_DIR/release/oir` >
  `<repo root>/target/release/oir`. If none exists the script prints
  `TURN_FAIL binary not found: ...` and exits 1.
- Env:
  - `TURN_N`: timed reps per scenario (default `5`, the official baseline
    口径 also used by `scripts/score.sh`; raise it for tighter medians).
  - `TURN_TIMEOUT_MS`: per-run timeout in ms (default `30000`).
- Output lines:
  - `TURN scenario=<name> median_ms=<x> n=<N> runs_ms=<comma-separated ms>`
    (one per scenario: `text`, `tool`, `long_history`).
  - `TURN_DONE binary=release/oir n=<N>`.

### score.sh

The repo-resident scoring script is `scripts/score.sh` (chosen location:
`scripts/`, alongside the other repo gates, so it runs from the checkout root
without extra path setup). Run it from anywhere inside the repo — it `cd`s to
the repo root derived from its own location:

```bash
bash scripts/score.sh
```

- It uses the in-repo `docs/design/code-slim-199/bench/turn.ts` (invoked with
  `OIR_BIN=<built binary>` and `TURN_N`).
- Env:
  - `CARGO_TARGET_DIR`: build + binary dir (default
    `/tmp/code-slim-target-<repo basename>`).
  - `TURN_N`: timed reps per scenario for the turn bench (default `5`).
  - `SCORE_SKIP_PERF=1`: skip the turn bench (perf progress then counts 0;
    `TURN_*` print `NA`).
- It counts LOC (Rust: all `apps/oir/**/*.rs` including tests, reformatted on a
  copy with `rustfmt --edition 2024 --config
  max_width=100,use_small_heuristics=Default` then line-counted, so widening
  `rustfmt.toml` cannot reduce LOC; panel: `apps/panel` `*.ts`/`*.tsx`/`*.mjs`
  excluding `node_modules` and `.nsh`), builds the release binary with the
  build flags above, and measures binary size.
- Output lines: `LOC_RUST=<n> LOC_PANEL=<n> LOC=<n>`, `SIZE=<bytes>`,
  `TURN_TEXT=<ms> TURN_TOOL=<ms> TURN_LONG=<ms> PERF_GEOMEAN=<ms>`,
  `PROGRESS loc=<0..1> size=<0..1> perf=<0..1>`, last line `SCORE=<0..100>`.
- Scoring: progress targets vs the campaign baseline constants are LOC -30%,
  SIZE -20%, PERF +50% (geomean of the `text` + `tool` medians, lower is
  faster), each clamped to `[0,1]`; `SCORE = 100 * mean(loc, size, perf)`.
  `TURN_LONG` is informational only and excluded from `PERF_GEOMEAN`/`SCORE`
  (text+tool geomean, unchanged campaign口径).
- On build failure it prints `BUILD_FAIL see <log>` and `SCORE=0` (exit 0).

### Runtime deps and platform notes

- Runtime deps: `bash`, `python3`, `bun` (runs `turn.ts` with
  `Bun.serve`/`Bun.spawn`), `rustfmt` + `cargo` (with `rust-src`) on `PATH`.
- File size uses `stat -c %s` with a `stat -f %z` (macOS/BSD) and
  `wc -c` fallback.
- `rustfmt --edition 2024` matches `rust-toolchain.toml` / `Cargo.toml`
  edition 2024.
- No `rsync` needed; `turn.ts` and `score.sh` only use `mktemp`/`mkdtemp`
  and standard file utilities.

## 3. Portability

- Mock SSE provider: local only (`127.0.0.1`, ephemeral port `0`); no external
  network, no ACP and no `agy` dependency.
- Isolation: every rep gets a fresh temp tree with a temp HOME,
  `OIR_CONFIG_DIR` and work dir — the real HOME is never touched.
- Daemon lifecycle: a one-shot run may leave a daemon for that temp HOME
  behind; the bench stops it with `oir serve stop` (untimed) before the temp
  tree is deleted, so no `oir __daemon` processes leak.
- No host-specific absolute paths (user directories, checkout paths) appear in
  the bench or scoring files: repo files are resolved relative to the repo root
  (or via env vars), and temp/build files go to `CARGO_TARGET_DIR` or `/tmp`.
- Oracle role for other platforms and future language rewrites: the contract
  is (a) the mock SSE wire format and per-scenario request counts, (b) the CLI
  surface `oir -p <prompt> --output-format json` plus `-s <session>` and
  `oir serve stop` under a temp HOME/`OIR_CONFIG_DIR`, and (c) the timing
  口径 (spawn → exit, warm-up excluded, median over `TURN_N`, setup turns and
  daemon cleanup untimed). A rewrite that reproduces these three reproduces
  the measurement.

## 4. Baselines

All numbers are medians over `TURN_N=5` timed reps with one excluded warm-up
rep. Numbers are only comparable within the same host/load conditions; the
load column matters on a shared host.

### Historical baseline (main 32617081, campaign constants in `scripts/score.sh`)

| constant | value |
|---|---|
| text median | 7.71 ms |
| tool median | 8.76 ms |
| `LOC_RUST0` | 83107 |
| `LOC_PANEL0` | 5751 |
| `LOC0` (sum) | 88858 |
| `SIZE0` | 4546904 B |

### Current main 3249cb0b, measured on baihu (Linux x86_64, 36 cores, shared host)

- Date/time: 2027-01-01 20:11 UTC.
- Load average (1-min): ~13 — 13.68 before / 13.68 after the `turn.ts` run;
  12.90 -> 12.11 for the `score.sh` run.
- Binary: fresh release build of main 3249cb0b at 2027-01-01T20:11:06Z,
  size 3,437,896 B, sha256
  `38f54aeaf5a666c7e000d0ad393462a62c42fbec00608e3575472bc6e44e2297`.

`turn.ts` (`TURN_N=5`, `OIR_BIN=<that binary>`):

| scenario | median |
|---|---|
| text | 4.43 ms |
| tool | 5.01 ms |
| long_history | 2.89 ms |

`score.sh` on main 3249cb0b:

```
LOC_RUST=72194 LOC_PANEL=4580 LOC=76774
SIZE=3437896
TURN_TEXT=4.42 TURN_TOOL=5.06 PERF_GEOMEAN=4.73
PROGRESS loc=0.453 size=1.000 perf=1.000
SCORE=81.78
```

(`TURN_LONG` is absent from that output because the external source `score.sh`
parses only `text`/`tool`, so `TURN_LONG` is not in its output; the in-repo
`scripts/score.sh` adds `TURN_LONG` (informational), and the direct `turn.ts`
run above gives long_history 2.89 ms.)

### Repo scripts/score.sh on the landed leg-01 tree (1257989507)

Same binary sha256 `38f54aea...`: `TURN_TEXT=4.51 TURN_TOOL=5.15
TURN_LONG=2.96 PERF_GEOMEAN=4.82 SCORE=81.78` (lead verify 20:20Z).

### Cross-check: in-repo turn.ts vs external source harness

Same binary `38f54aea...`, 2027-01-01T20:21:20Z, load 4.15, `TURN_N=5`:

| scenario | in-repo turn.ts | external source harness |
|---|---|---|
| text | 4.53 ms | 4.28 ms |
| tool | 5.12 ms | 5.24 ms |
| long_history | 2.81 ms | 3.02 ms |

Same magnitude (max 1.07x), so the in-repo port has the same口径 as the source
harness.

### leg-03 independent re-measure + cross-check (this mount, clean target)

Forced fresh release build after `rm -rf /var/tmp/oir-213-target-<mount basename>`
(no cached target dir; the same release build is reproducible: identical sha256
to main 3249cb0b above).

- Date/time: 2027-01-01 20:31:50Z (start) — 20:33:27Z (end of `score.sh`).
- Load average: 4.21 5.24 6.25 before / 4.72 5.47 6.26 after `score.sh`;
  4.35 5.38 6.22 before and after the external run.
- Binary: built at 2027-01-01T20:33:26Z, size 3,437,896 B, sha256
  `38f54aeaf5a666c7e000d0ad393462a62c42fbec00608e3575472bc6e44e2297`.

In-repo `bash scripts/score.sh` (in-repo `turn.ts`, `TURN_N=5`):

```
LOC_RUST=72194 LOC_PANEL=4580 LOC=76774
SIZE=3437896
TURN_TEXT=4.22 TURN_TOOL=5.13 TURN_LONG=2.79 PERF_GEOMEAN=4.65
PROGRESS loc=0.453 size=1.000 perf=1.000
SCORE=81.78
```

External source harness (the read-only reference harness used in the
cross-check above) on the SAME binary (`OIR_BIN`, `TURN_N=5`, 20:33:31Z):

| scenario | in-repo turn.ts | external source harness | ratio |
|---|---|---|---|
| text | 4.22 ms | 4.38 ms | 1.04x |
| tool | 5.13 ms | 5.13 ms | 1.00x |
| long_history | 2.79 ms | 2.97 ms | 1.06x |

All three medians agree within 1.06x (threshold 1.5x). Fallback binary
resolution with `OIR_BIN` unset and `TURN_N=1`: (a) only `CARGO_TARGET_DIR`
set → text 4.72 / tool 5.63 / long_history 2.89 ms, exit 0; (b) both unset with
a temporary `<repo>/target/release/oir` symlink → text 5.15 / tool 5.60 /
long_history 3.05 ms, exit 0 (symlink and `target/` removed afterwards).

## 5. measure.sh / #[ignore] probes audit

- There is NO `measure.sh` in this repo (not in the tree; main history has 4
  commits — 32d0d7d8 init, 3292c34e, 32a7e5f2, 3249cb0b — and none of them
  added a `measure.sh`, `score.sh`, `turn.ts` or `docs/design/code-slim-199`),
  and no `docs/design/code-slim-199` existed
  before this milestone. The turn bench therefore complements, and does not
  replace, the repo's `#[ignore]` cargo probes, which measure in-process
  micro-costs.
- Real `#[ignore]` perf probes (grep-verified):
  - `apps/oir/tests/unit/kernel/agent/cache_tests.rs:108` —
    `#[ignore = "perf probe"]` (`bench_build_messages_cost`).
  - `apps/oir/tests/unit/kernel/llm/tests/mod.rs:84` —
    `#[ignore = "perf probe; run with --ignored --nocapture"]`
    (`perf_c1_opts_probe`).
  - `apps/oir/tests/unit/kernel/turn/tests/perf_c1.rs:60` —
    `#[ignore = "perf probe; run with --ignored --nocapture"]`
    (`perf_c1_request_bytes_probe`).
- The other `#[ignore]` tests are live-gateway / schema-regeneration ones:
  - `apps/oir/tests/unit/kernel/llm/tests/suite/live.rs:8` — live gateway
    (requires an API key and network).
  - `apps/oir/tests/unit/kernel/turn/tests/codemode.rs:66` — live gateway
    (requires a configured provider and network).
  - `apps/oir/tests/unit/kernel/peer/tests/real_agy.rs:26` — needs a local
    `agy` install and model access.
  - `apps/oir/tests/unit/kernel/store/tests/suite/schema_image.rs:258` —
    rewrites the in-tree schema image; run manually after SCHEMA edits.
- `AGENTS.md` documents `cargo test -p oir -- --ignored` (7 `#[ignore]` tests,
  each carrying a reason).
