# OIR-220 before-change capture baseline (pre-change tree)

- Date (UTC): 2027-01-02, capture window 14:07–14:12 UTC (build 14:08:51Z,
  capture run 14:10Z).
- Host load (uptime at capture): 14:10:09 UTC, load average 7.69, 7.37, 7.33
  (1m / 5m / 15m).
- Tree: relay/oir main `327a4309a8f90f` (pre-change; branch oir-220-leg-01
  forked from best = main 327a4309; no apps/ or crates/ source changed in
  this leg).
- Build command (fresh release binary):
  ```bash
  export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/share/mise/shims:$PATH"
  export RUSTC_BOOTSTRAP=1
  export CARGO_TARGET_DIR=/var/tmp/oir-220-target-oir-220-leg-01
  export RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"
  cargo build --release -p oir -Zbuild-std=std,panic_abort
  ```
  (host cargo fork ignores CARGO_TARGET_DIR and writes ./target/release/oir,
  and needs a writable CARGO_HOME for its shared-deps tree; the binary was
  copied verbatim to `/var/tmp/oir-220-target-oir-220-leg-01/release/oir`
  and archived at `/var/tmp/oir-220-before-oir-220-leg-01/release/oir`.)

## Binary identity

| field | value |
|---|---|
| version | `oir 0.0.16` |
| sha256 | `6f9a0ce9d2d84db5e84938fe29a328222e11617986a746aee0e5d2af0c49f5e5` |
| size | 3609792 bytes |
| mtime | 2027-01-02T14:08:51Z |
| newest source mtime | 2027-01-02T08:50:04Z (`apps/oir/src/kernel/store/template.rs`, `apps/oir/src/client/daemon/spawn.rs`, `apps/oir/src/client/daemon/spawn_cmd.rs` tie at 1798879804) |
| binary newer than newest source | yes |

Copies with identical sha256: `/var/tmp/oir-220-target-oir-220-leg-01/release/oir`
and `/var/tmp/oir-220-before-oir-220-leg-01/release/oir`.
A fresh rebuild by `accept.sh` at 14:11:15Z reproduced the same
sha256 `6f9a0ce9...` and size 3609792 (mtime 2027-01-02T14:11:15Z), and a
second rebuild at 14:15:55Z again produced the same sha256/size — the
build is bit-reproducible on this host.

## Run command

```bash
SIDE=both SCENARIO=all \
  OIR_BIN=/var/tmp/oir-220-target-oir-220-leg-01/release/oir \
  PI_BIN=/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  bun docs/design/oir-220/bench/capture.ts
```

Pinned fixtures and capture-line field definitions are in
`docs/design/oir-220/bench/README.md`. Work dir is pinned to
`<tmpdir()>/oir-220-capture/work` (`/tmp/oir-220-capture/work` here) so the
system prompt's trailing `<cwd>` section is byte-identical in every run;
HOME/config are fresh mkdtemp dirs per scenario and oir daemons are stopped
untimed (`serve stop`, same HOME/OIR_CONFIG_DIR) before each tree is
removed. The capture was run twice (14:09 and 14:10 UTC) with byte-identical
results.

## oir text scenario (8 turns, 1 request each, total 8 requests)

```
CAPTURE side=oir scenario=text turn=1 req=1 req_bytes=5827 system_role=system system_chars=4826 tools_chars=527 messages_chars=5167 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=2 req=1 req_bytes=6500 system_role=system system_chars=4826 tools_chars=527 messages_chars=5840 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=3 req=1 req_bytes=7173 system_role=system system_chars=4826 tools_chars=527 messages_chars=6513 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=4 req=1 req_bytes=7846 system_role=system system_chars=4826 tools_chars=527 messages_chars=7186 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=5 req=1 req_bytes=8519 system_role=system system_chars=4826 tools_chars=527 messages_chars=7859 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=6 req=1 req_bytes=9192 system_role=system system_chars=4826 tools_chars=527 messages_chars=8532 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=7 req=1 req_bytes=9865 system_role=system system_chars=4826 tools_chars=527 messages_chars=9205 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=text turn=8 req=1 req_bytes=10538 system_role=system system_chars=4826 tools_chars=527 messages_chars=9878 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
```

Per-turn table (text):

| turn | req_bytes | system_chars | tools_chars | messages_chars | delta vs prev turn |
|---:|---:|---:|---:|---:|---:|
| 1 | 5827 | 4826 | 527 | 5167 | — |
| 2 | 6500 | 4826 | 527 | 5840 | 673 |
| 3 | 7173 | 4826 | 527 | 6513 | 673 |
| 4 | 7846 | 4826 | 527 | 7186 | 673 |
| 5 | 8519 | 4826 | 527 | 7859 | 673 |
| 6 | 9192 | 4826 | 527 | 8532 | 673 |
| 7 | 9865 | 4826 | 527 | 9205 | 673 |
| 8 | 10538 | 4826 | 527 | 9878 | 673 |

```
CAPTURE_TOTAL side=oir scenario=text turns=8 reqs=8 total_bytes=65460 first_req_bytes=5827 last_req_bytes=10538 slope_bytes_per_turn=673.00 first_to_last_delta=4711 est_tokens=16365 slope_est_tokens_per_turn=168.25
```

## oir tool scenario (4 turns, 2 requests each, total 8 requests)

```
CAPTURE side=oir scenario=tool turn=1 req=1 req_bytes=5827 system_role=system system_chars=4826 tools_chars=527 messages_chars=5167 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=1 req=2 req_bytes=55442 system_role=system system_chars=4826 tools_chars=527 messages_chars=54782 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=2 req=1 req_bytes=56115 system_role=system system_chars=4826 tools_chars=527 messages_chars=55455 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=2 req=2 req_bytes=105730 system_role=system system_chars=4826 tools_chars=527 messages_chars=105070 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=3 req=1 req_bytes=106403 system_role=system system_chars=4826 tools_chars=527 messages_chars=105743 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=3 req=2 req_bytes=156018 system_role=system system_chars=4826 tools_chars=527 messages_chars=155358 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=4 req=1 req_bytes=156691 system_role=system system_chars=4826 tools_chars=527 messages_chars=156031 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
CAPTURE side=oir scenario=tool turn=4 req=2 req_bytes=206306 system_role=system system_chars=4826 tools_chars=527 messages_chars=205646 system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57
```

Per-turn table (tool):

| turn | req | req_bytes | system_chars | tools_chars | messages_chars | delta vs prev req |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 1 | 5827 | 4826 | 527 | 5167 | — |
| 1 | 2 | 55442 | 4826 | 527 | 54782 | 49615 (tool result arrives) |
| 2 | 1 | 56115 | 4826 | 527 | 55455 | 673 (final reply + next prompt) |
| 2 | 2 | 105730 | 4826 | 527 | 105070 | 49615 |
| 3 | 1 | 106403 | 4826 | 527 | 105743 | 673 |
| 3 | 2 | 156018 | 4826 | 527 | 155358 | 49615 |
| 4 | 1 | 156691 | 4826 | 527 | 156031 | 673 |
| 4 | 2 | 206306 | 4826 | 527 | 205646 | 49615 |

```
CAPTURE_TOTAL side=oir scenario=tool turns=4 reqs=8 total_bytes=848532 first_req_bytes=5827 last_req_bytes=156691 slope_bytes_per_turn=50288.00 first_to_last_delta=150864 est_tokens=212133 slope_est_tokens_per_turn=12572.00
```

## System/tools baseline (frozen for the retention change)

All 16 oir requests across both scenarios agree:

- `system_role=system`, `system_chars=4826`,
  `system_sha256=a55ee70ff39ab50be9204fec9cb4f23d0ede4ef6a4d204a9c4f09a7d029ecd1a`
- `tools_chars=527`,
  `tools_sha256=f9b1624832eb52ad376b546677eed8ff2015a8981be5353dc1b034ec45b5da57`

Recorded in `docs/design/oir-220/bench/system-baseline.json` (source
"pre-change relay/oir main 327a4309a8f90f"). The `system_chars` includes
the root `<cwd>\n/tmp/oir-220-capture/work\n</cwd>` section
(`apps/oir/src/kernel/turn/prompt_sections.rs`); pinning the work dir is
what makes `system_sha256` stable across runs.

## Comparison with the handoff baseline

| scenario | metric | handoff oir | before oir (this run) | delta |
|---|---|---:|---:|---:|
| text | total bytes | 66,512 | 65,460 | -1,052 (-1.58%) |
| text | slope B/turn | 674 | 673.00 | -1.00 (-0.15%) |
| text | first request (implied) | 5,955 | 5,827 | -128 (-2.15%) |
| tool | total bytes | 852,640 | 848,532 | -4,108 (-0.48%) |
| tool | first request | 5,779 | 5,827 | +48 (+0.83%) |
| tool | last (4th turn first req) | 157,093 | 156,691 | -402 (-0.26%) |
| tool | slope B/turn | ~50,438 | 50,288.00 | -150 (-0.30%) |
| combined | total bytes | 919,152 | 913,992 | -5,160 (-0.56%) |
| combined | est tokens (bytes/4) | 229,788 | 228,498 | -1,290 |

Text first request implied from handoff text total/slope:
`(66512 - 674*28)/8 = 5955`. Tool slope from handoff first/last:
`(157093 - 5779)/3 = 50438`.

### Deviation itemization (all < 5% except PI text total, explained below)

**oir text (-1.58% total, -0.15% slope)** — exact decomposition:
`-1052 = 8 * (-128 first-request base) + 28 * (-1 B/turn slope)`.
- Per-turn slope: our pinned fixtures are exactly 207-char prompt + 403-char
  reply = 610 chars, plus 63 B of JSON message envelope
  (`{"role":"user","content":...},{"role":"assistant","content":...}`)
  = 673 B/turn. Handoff slope 674 -> 1 B/turn difference only.
- First request 5,827 = messages 5,167 (includes messages[0] system
  content 4,826 + message JSON framing + the user turn message) + tools 527
  + 133 B of other top-level fields (`model`, `max_tokens`,
  `reasoning_effort`, `stream`, `stream_options` keys/values). The handoff
  implied base is 128 B larger; with the same 674 slope that alone is
  8 * 128 = 1,024 B of the 1,052 B total delta. The handoff's exact
  system-prompt bytes/cwd path/model fields are not recorded, so the 128 B
  constant offset cannot be attributed to one field; it does not affect the
  A/B (before/after) delta because both sides use this pinned rig and the
  system/tools baseline is hash-frozen.

**oir tool (-0.48% total, -0.30% slope)** — exact decomposition using
`A` = turn-1 first request, `D` = first-request growth per turn,
`E` = second-request growth over its turn's first request
(`total = 2*(4A + 6D) + 4E`):
- ours: A=5827, D=50288, E=49615 -> total 848,532.
- handoff: A=5779, D=50438, E=50288 (derived from its total, first and
  last) -> total 852,640.
- delta: `2*(4*48 + 6*(-150)) + 4*(-673) = -4108`:
  - `A +48 B`: our tool turn prompt is the same pinned 207-char prompt as
    text; the handoff tool first request was 5,779 vs its implied text first
    5,955, i.e. its tool prompt was ~176 chars shorter.
  - `D -150 B/turn`: our per-turn growth is `E + 673` where 673 is the
    text-style final-reply+next-prompt message pair; handoff's tool
    scenario used a much shorter final reply/next prompt (~150 B/turn,
    D - E = 150), offsetting a larger tool result.
  - `E -673 B`: our 128 KiB file / read output is slightly smaller than
    the handoff's: `read` renders numbered lines
    (`<lineNo>:<text>`, `MAX_RESPONSE_CHARS = MAX_OUTPUT - 1024 = 48,976`,
    `apps/oir/src/tools/files/read_window.rs:16`) and stops before the cap;
    1024 lines of 127 chars (width 4) yield truncated numbered output whose
    JSON-serialized tool message adds 49,615 - tool_call/reply envelope.
    The ~0.5% tool-result difference is line layout / JSON escaping, not a
    policy difference (the full ~49 KB read result still enters history).
- Ceiling check: text 65,460 <= 68,644 and tool 848,532 <= 892,404 (PI
  1.6.0 handoff ceilings).

## PI 1.6.0 side (same window, main 口径)

PI version: `1.6.0` (`node <cli.js> --version`), bundle
`/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js`,
run with `node` v24.24.0 (never bun). Command shape every turn:
`node <cli.js> -p <prompt> --model mock/m --session-id oir220`
(HOME=temp tree, `PI_OFFLINE=1`, `COLUMNS=80`, cwd=pinned work dir).

```
CAPTURE_TOTAL side=pi scenario=text turns=8 reqs=8 total_bytes=63752 first_req_bytes=5526 last_req_bytes=10412 slope_bytes_per_turn=698.00 first_to_last_delta=4886 est_tokens=15938 slope_est_tokens_per_turn=174.50
CAPTURE_TOTAL side=pi scenario=tool turns=4 reqs=8 total_bytes=882680 first_req_bytes=5526 last_req_bytes=163263 slope_bytes_per_turn=52579.00 first_to_last_delta=157737 est_tokens=220670 slope_est_tokens_per_turn=13144.75
```

PI per-request raw lines (text then tool, 16 requests; all share
`system_role=system system_chars=2226 tools_chars=2841`,
`system_sha256=d3171ea104e9a14719e98318c107f5ac1ea0cec4a3a69a7185c9b815fc94d0d6`,
`tools_sha256=98d02b1aa0893b1bcf902471a8652b6064923217c40272cee3f3f41f6aa79482`):

| scenario | turn | req | req_bytes | messages_chars |
|---|---:|---:|---:|---:|
| text | 1 | 1 | 5526 | 2553 |
| text | 2 | 1 | 6224 | 3251 |
| text | 3 | 1 | 6922 | 3949 |
| text | 4 | 1 | 7620 | 4647 |
| text | 5 | 1 | 8318 | 5345 |
| text | 6 | 1 | 9016 | 6043 |
| text | 7 | 1 | 9714 | 6741 |
| text | 8 | 1 | 10412 | 7439 |
| tool | 1 | 1 | 5526 | 2553 |
| tool | 1 | 2 | 57407 | 54434 |
| tool | 2 | 1 | 58105 | 55132 |
| tool | 2 | 2 | 109986 | 107013 |
| tool | 3 | 1 | 110684 | 107711 |
| tool | 3 | 2 | 162565 | 159592 |
| tool | 4 | 1 | 163263 | 160290 |
| tool | 4 | 2 | 215144 | 212171 |

PI 1.6.0 comparison with the handoff PI numbers:

| scenario | metric | handoff PI | PI 1.6.0 (this run) | delta |
|---|---|---:|---:|---:|
| text | total bytes | 68,644 | 63,752 | -4,892 (-7.13%) |
| text | slope B/turn | 699 | 698.00 | -1.00 (-0.14%) |
| text | first request (implied) | 6,134 | 5,526 | -608 (-9.91%) |
| tool | total bytes | 892,404 | 882,680 | -9,724 (-1.09%) |
| tool | first request | 5,958 | 5,526 | -432 (-7.25%) |
| tool | last | 164,478 | 163,263 | -1,215 (-0.74%) |
| tool | slope B/turn | ~52,840 | 52,579.00 | -261 (-0.49%) |
| combined | total bytes | 961,048 | 946,432 | -14,616 (-1.52%) |

PI text total deviates -7.13% (> 5%), itemized:
- Slope matches (-0.14%): `698 = 207 + 403 + 88` B of PI message envelope
  per turn vs handoff 699.
- The whole total deviation is the first-request base:
  `-4892 = 8 * (-608) + 28 * (-1)`. Our PI 1.6.0 system = 2,226 chars and
  tools = 2,841 chars match the finder probe of the same PI 1.6.0 bundle
  exactly (see `finder-pi-multiturn.md`), and first request = 5,526 B.
  The handoff implied first request (from its total and slope) is 6,134 B,
  608 B larger. Possible sources: handoff's PI session ran with extra
  project/session context or different model fields; they are not recorded,
  so this offset is only itemized, not reconstructed.
- Tool first request: handoff 5,958 vs implied text first 6,134 -> its tool
  prompt was ~176 chars shorter than its text prompt; our fixtures use the
  same 207-char prompt on both scenarios, hence -432 B
  (608 - 176 = 432). PI tool total delta
  `-9724 = 2*(4*(-432) + 6*(-261)) + 4*(-784)`: first base -432, slope
  -261 B/turn, tool-result/second-request increment E = 51,881 vs handoff
  E = 52,665 (-784), consistent with a slightly smaller/escaped read result
  in our pinned 128 KiB fixture.
- The milestone 5% line still uses the fixed handoff PI baseline 961,048 as
  briefed; our measured PI 1.6.0 combined (946,432) is 1.52% below it, so
  the acceptance target is not made easier by this deviation.

## Net accounting against the milestone baseline (pre-change, informational)

- oir combined = 65,460 + 848,532 = 913,992 B (est tokens 228,498).
- PI baseline (-handoff fixed, briefed) = 961,048 B.
- net win = 100 * (1 - 913,992 / 961,048) = 4.90%.
- 5% target line = 912,995 B -> pre-change oir misses it by 997 B
  (`OIR220_TARGET_HIT=no`; expected before the retention change, so
  `accept.sh` reports it non-fatally and `STRICT_TARGET=1` fails).
- Single-scenario ceilings vs PI baseline: text 65,460 <= 68,644,
  tool 848,532 <= 892,404 -> both pass pre-change.
- `docs/design/oir-220/bench/accept.sh` on this pre-change tree:
  - default mode (verify command shape: node_modules symlink + CARGO_TARGET_DIR):
    exit 0, `gate ok` (fmt clippy test 647 passed lite features guardrail lint
    lines300 boundary panel), `OIR220_SYSTEM_SHA_MATCH=yes` /
    `OIR220_TOOLS_SHA_MATCH=yes` (16 requests), turn bench numeric
    (text 26.72ms / tool 39.29ms / long_history 7.44ms, n=5), `OIR220_ACCEPT_OK`,
    `OIR220_COMBINED=913992 OIR220_NET_WIN_PCT=4.90 OIR220_TARGET_HIT=no`.
  - `STRICT_TARGET=1`: exit 1, `OIR220_STRICT_TARGET` FAIL line
    (`combined=913992 > 912995`), `OIR220_ACCEPT_FAILED`. A second strict
    run (14:22Z) passed the whole gate (`ok test: 647 passed`, `gate ok`)
    and failed ONLY on the strict target line; a fresh rebuild again gave
    sha256 `6f9a0ce9...` size 3609792.
  - Note: the first strict run (14:15Z, host load ~11-13 from unrelated
    jobs) also hit a load-sensitive timing flake in the gate:
    `daemon_bash_does_not_block_other_session` ("B blocked behind A's bash:
    4.178s"); re-running `bash scripts/check.sh test` alone right after
    passed 647/647, and the 14:22Z strict run passed it too. No source was
    changed in this leg, so the flake is environmental (host load), not a
    regression.

## Limitations / notes

- Mock fixed replies cannot measure real re-read behaviour; see
  `bench/README.md` limitations.
- Numbers are comparable only on this host/build/口径; binary identity is
  recorded above.
