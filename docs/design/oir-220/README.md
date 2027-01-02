# OIR-220 — multi-turn token retention (history preview + retained reference)

Milestone OIR-220 keeps the event store lossless while the model-bound
projection of oversized `tool_result` payloads becomes a bounded head/tail
preview plus an absolute path to the retained full text (`retention.md`).
This file is the milestone entry; the measured evidence lives in
`before.md`, `retention.md`, `ab.md`, `net-accounting.md` and
`bench/README.md`.

## Verdict (first screen)

**Combined-suite verdict (oir after vs fixed PI handoff baseline):**

- oir after combined = text 65,460 + tool 112,200 = **177,660 B**
  (est. tokens 44,415 at bytes/4).
- PI baseline (fixed by the milestone handoff) = 68,644 + 892,404 =
  **961,048 B**.
- **Net win = 100 * (1 - 177,660 / 961,048) = 81.51%** (81.5139%), vs the
  >= 5% line.
- 5% target line = floor(0.95 * 961,048) = **912,995 B**: 177,660 <= 912,995
  -> **HIT** (margin 735,335 B). `accept.sh` prints
  `OIR220_COMBINED=177660 OIR220_NET_WIN_PCT=81.51 OIR220_TARGET_HIT=yes`.
- Single-scenario check (neither scenario worse than PI):
  - text 65,460 <= 68,644 -> **PASS** (-3,184 B, -4.64%)
  - tool 112,200 <= 892,404 -> **PASS** (-780,204 B, -87.43%)
- Same-window PI 1.6.0 drift note: PI 1.6.0 measured in this leg's window =
  63,752 + 882,680 = 946,432 B (byte-identical to the 14:10Z window in
  `before.md`, -14,616 B / -1.52% vs the fixed handoff baseline). Against the
  same-window PI measurement, oir after is **81.23%** net win
  (5% line floor(0.95 * 946,432) = 899,110 -> HIT by 721,450 B). The milestone
  verdict uses the fixed handoff baseline 961,048 as briefed; both readings hit
  the 5% line.
- Before-vs-after (same window, fresh binaries): combined 913,992 -> 177,660 =
  **-736,332 B (-80.56%)**; text 65,460 -> 65,460 (0 B, unchanged by design),
  tool 848,532 -> 112,200 (-736,332 B, -86.78%). Pre-change oir missed the 5%
  line by 997 B (4.90%), matching `before.md`.

**System + tools hash equality evidence (prompt freeze):**

- All 16 provider requests before and all 16 after (both passes) carry:
  - `system_role=system`, `system_chars=4826`,
    `system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a`
  - `tools_chars=527`,
    `tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57`
- Exactly equal to `bench/system-baseline.json` (captured from the pre-change
  tree, relay/oir main `327a4309a8f90f`). `accept.sh` asserts this per
  captured request and prints `OIR220_SYSTEM_SHA_MATCH=yes requests=16 ...` and
  `OIR220_TOOLS_SHA_MATCH=yes requests=16 ...`. No prompt, codemode prompt or
  tool-description byte changed.

**Slope + total comparison (same-window before / after vs PI):**

| scenario | metric | before (oir pre-change) | after (oir retention) | PI 1.6.0 (same window) | PI handoff fixed baseline |
|---|---|---:|---:|---:|---:|
| text | total bytes | 65,460 | 65,460 | 63,752 | 68,644 |
| text | slope B/turn | 673.00 | 673.00 | 698.00 | 699 |
| text | est tokens (bytes/4) | 16,365 | 16,365 | 15,938 | 17,161 |
| text | slope est tokens/turn | 168.25 | 168.25 | 174.50 | 174.75 |
| tool | total bytes | 848,532 | 112,200 | 882,680 | 892,404 |
| tool | slope B/turn | 50,288.00 | 4,267.30 | 52,579.00 | ~52,840 |
| tool | est tokens (bytes/4) | 212,133 | 28,050 | 220,670 | 223,101 |
| tool | slope est tokens/turn | 12,572.00 | 1,066.83 | 13,144.75 | ~13,210 |
| combined | total bytes | 913,992 | 177,660 | 946,432 | 961,048 |
| combined | est tokens (bytes/4) | 228,498 | 44,415 | 236,608 | 240,262 |

## Sections

- `before.md` — pre-change baseline capture (leg-01): binary identity,
  per-turn raw `CAPTURE` lines for text (8 turns) and tool (4 turns x 2
  requests), PI 1.6.0 side, deviation itemization vs the handoff baseline.
- `retention.md` — the retention design (leg-02): Option B projection layer,
  `RETAIN_THRESHOLD=4096`, preview sizes (FILE 2048/1024, SHELL 1024/2048),
  deterministic retained path, call sites, tests, >50 KB pass-through, full-text
  read-back path, limitations.
- `ab.md` — same-window A/B (this leg): fresh binary identities for both
  trees, alternating capture passes (before -> after -> PI -> after -> before)
  with byte-determinism, per-turn request-byte tables, slopes/totals, verdict
  arithmetic, same-window PI drift note, same-window turn-bench A/B.
- `net-accounting.md` — net accounting: what the mock capture measures and
  cannot measure, the existing full-text read path (`read` paging windows
  <= ~4 KB, `bash` grep/sed), a transparent assumption-based estimate of
  real-model re-read cost vs the measured 46,021 B/request saving, the
  Mac/real-model retest item (待 Mac/真实模型复测), and what is not covered
  (no GC of retained files, images unchanged).
- `bench/README.md` — capture rig + `accept.sh` + `system-baseline.json`
  reference (env, pinned fixtures, capture line definitions, limitations).
- `acceptance.md` — milestone acceptance record (leg-04: final binary
  identity, `accept.sh` default + `STRICT_TARGET=1`, full `scripts/e2e.sh`
  stages + logs/load, turn bench, reachability tests, should-fix resolution,
  docs consistency, open limitations).

## Reproduction

Milestone verify (rebuilds a fresh release binary, captures, checks
system/tools hashes against `bench/system-baseline.json`, enforces the
per-scenario ceilings, runs the 10-stage `scripts/check.sh` gate and the turn
bench, prints `OIR220_COMBINED` / `OIR220_NET_WIN_PCT` / `OIR220_TARGET_HIT`):

```bash
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
export CARGO_TARGET_DIR=/var/tmp/oir-220-target-$(basename "$PWD")
trap 'rm -f node_modules' EXIT
ln -sfn /home/jun/.oir/relay/oir/deps/root/node_modules node_modules
bash docs/design/oir-220/bench/accept.sh
STRICT_TARGET=1 bash docs/design/oir-220/bench/accept.sh
```

Capture A/B and turn bench: see the "Reproduce" section of `ab.md`.
Full-text read-back tests: `cargo test -p oir --lib retain`.

## Binary identities

| side | source tree | version | sha256 | size | mtime UTC | newest source mtime UTC |
|---|---|---|---|---:|---|---|
| before | export of relay/oir main `327a4309a8f90f` (`/var/tmp/oir-220-before-src`), fresh release build 2027-01-02T14:56:38Z–14:58:14Z | oir 0.0.16 | `6f9a0ce9d2d84db5e84938fe29a328222e11617986a746aee0e5d2af0c49f5e5` | 3609792 | 2027-01-02T14:58:14Z | 2027-01-02T08:50:04Z |
| after | oir-220-best `123c4324305f02` (workspace `oir-220-leg-03`, leg-01 rig + leg-02 retention), fresh release build 2027-01-02T14:58:14Z–14:59:50Z | oir 0.0.16 | `05ee7f93855b6c3c49f06d3cf16fedb321b4d48c908d94f20115f141e26cb5ad` | 3612544 | 2027-01-02T14:59:50Z | 2027-01-02T14:55:01Z |

Both binaries match the sha256/size recorded in `before.md` (before) and the
leg-02 record (after); the build is bit-reproducible on this host. Detailed
identity table and build env are in `ab.md`. The final leg-04 tree (Part A
retain.rs fix) rebuilds a new binary identity recorded in `acceptance.md`;
the capture bytes (65460 / 112200 / 177660) are unchanged.

## Limitations and Mac/real-model retest

- The capture rig's mock provider returns fixed replies and never reads a
  retained file: the measured numbers are **saved request-history bytes**, not
  real-model re-read behaviour. The real-model re-read cost estimate and the
  待 Mac/真实模型复测 command template are in `net-accounting.md`.
- Recovering a 49 KB read result from the retained file needs ~13-14 paging
  `read` calls with windows that keep the returned content <=
  `RETAIN_THRESHOLD = 4096` bytes (a window returning >4 KB is itself
  re-previewed; requesting the whole file in one window wastes a call). This is
  an assumption-based estimate, not a measured real-model number.
- Retained files are never garbage-collected (same as existing `tool-output`
  spill files); image fields are unchanged by the projection.
- Turn-bench numbers are within host-load noise (load ~8.4-9.0 during the A/B
  window; medians vary +-30% run to run; tool scenario +5.34 ms on the
  median-of-medians, not consistently reproduced — see `ab.md`).
- Numbers are comparable only on this host/build/口径; binary identity and
  dates are recorded above and in `ab.md`.
