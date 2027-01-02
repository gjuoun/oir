# OIR-221 warm-session bench (`warm-turn.ts`) — run notes & 口径

`warm-turn.ts` measures oir vs PI 1.6.0 when BOTH sides are already started
(warm-start excluded, untimed): one Bun.serve mock SSE provider, the same
scripted 16-turn dialogue on both sides (odd turns 1,3,..,15 = text turn; even
turns 2,4,..,16 = tool turn that reads a real 131072-byte `big.txt`), per-turn
JSONL records + machine-readable summary lines. Per-turn load = 1-min
`/proc/loadavg`; formal runs require load < 20 (recorded before/after plus per
record). This bench complements (does not replace) the 219 cold one-shot
口径.

## Run

```bash
export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
CARGO_TARGET_DIR=/tmp/oir-221-target-<mount> RUSTC_BOOTSTRAP=1 \
  RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" \
  cargo build --release -p oir -Zbuild-std=std,panic_abort
# run 1 (oir first), then run 2 (pi first) for the ABBA pair:
OIR_BIN=/tmp/oir-221-target-<mount>/release/oir RUN=1 RUN_ORDER=oir-pi \
  OUT_JSONL=docs/design/oir-221/raw/run1.jsonl \
  bun docs/design/oir-221/bench/warm-turn.ts
OIR_BIN=/tmp/oir-221-target-<mount>/release/oir RUN=2 RUN_ORDER=pi-oir \
  OUT_JSONL=docs/design/oir-221/raw/run2.jsonl \
  bun docs/design/oir-221/bench/warm-turn.ts
```

No `/home/jun` literal is baked into the script: `PI_BIN` defaults to
`$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js` (npm pack,
node >= 22.19 — bun crashes on PI's bundle), `OIR_BIN` defaults to
`$CARGO_TARGET_DIR/release/oir` or `target/release/oir`.

## Env vars

| var | default | meaning |
|---|---|---|
| `OIR_BIN` | `$CARGO_TARGET_DIR/release/oir` / `target/release/oir` | oir release binary |
| `PI_BIN` | `$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js` | PI 1.6.0 bundle (`.js` -> spawned via `node`) |
| `RUN` | `1` | run label, normalized to `run<N>`; must match `OUT_JSONL` basename `run<N>.jsonl` |
| `RUN_ORDER` | `oir-pi` | `oir-pi` or `pi-oir` (ABBA: run 1 = oir-pi, run 2 = pi-oir) |
| `OUT_JSONL` | `./<run>.jsonl` | per-turn JSONL output path (truncated at start, then appended) |
| `TURN_TIMEOUT_MS` | `30000` | per-turn (and warm-start) timeout |
| `DEBUG_PI` | unset | `1` dumps PI rpc event types to stderr |

## 口径 (measured & checked by the harness; formal load<20 gate is external)

**Warm-start exclusion.** Each side gets a fresh temp HOME + config + work
dir per run. Before turn 1, each side is started UNTIMED and the warm-start ms
is printed in `WARM_START side=... ms=...` (not part of any turn):
- oir: `oir serve start` (per-config-dir daemon, socket `<cfg>/daemon.sock`) —
  the daemon pid is captured before/after and asserted unchanged
  (`DAEMON_PROOF`).
- PI: `node cli.js --mode rpc --model mock/m --session-id warmbench` with
  `PI_OFFLINE=1`; warm-start = spawn -> first `get_state` response.
Session creation happens on turn 1 on both sides (warm-start excludes only
process/daemon start, not session creation). **Declared turn-1 asymmetry:**
PI's persistent rpc process opens its session BEFORE the rpc loop attaches to
stdin (`runRpcMode` enters with `runtimeHost.session`), so PI's session open
is prepaid inside PI's untimed warm-start; oir's `serve start` daemon stays
lazy (`apps/oir/src/client/daemon/preload.rs:6`) and its first request on
turn 1 pays the store/config preload. This affects turn 1 ONLY; marginal
turn2..16 medians are unaffected.

**Timing.** oir wall_ms = t1 - t0 with t0 = just before spawning the fresh CLI
client `oir -p <prompt> --output-format json -s warmbench`, t1 = CLI process
exit. PI wall_ms = t1 - t0 with t0 = just before writing the prompt JSON line
to the persistent rpc process stdin, t1 = `agent_settled` event received
(after `agent_end`). TTFT (both sides) = t0 -> mock server timestamp when it
writes the FIRST delta chunk of the turn's first provider request (content
OR tool_calls; a tool turn's first delta is its tool_calls chunk); the mock is
zero-latency so TTFT measures the pre-model path. Harness asserts
`ttft_ms <= wall_ms`.

**Request count.** Odd turns (text): 1 provider request. Even turns (tool):
request #1 -> `sseToolCall("read",{path:"big.txt"})`, request #2 -> `sseText`
final reply = 2 provider requests; PI executes the built-in read itself and
loops back to the provider. `req_count` is recorded and asserted per turn
(24 per side per run); mismatch aborts.

**Request body segmentation** (per request; raw body parsed as JSON; all byte
lengths are UTF-8 bytes; this is a true partition of each raw request body):
- `req_bytes_total` = byte length of the raw request body
- `req_bytes_tools` = bytes of `JSON.stringify(body.tools)` (0 if absent)
- `req_bytes_system` = bytes of `JSON.stringify(messages[0])` when
  `messages[0].role` is `system` or `developer`, else 0
- `req_bytes_history` = bytes of `JSON.stringify(remaining messages)`
- `req_bytes_envelope` = `total - system - tools - history` (per request;
  model / stream / stream_options etc. remainder, asserted >= 0)

**Per-turn aggregation** over ALL provider requests in the turn (1 for text,
2 for tool): `req_count`, `req_bytes_total`, `req_bytes_system`,
`req_bytes_tools`, `req_bytes_history`, `req_bytes_envelope` are ALL SUMMED
over the turn's requests, so system + tools + history + envelope == total
exactly with no plug (carried context is billed once per request — the
correct multi-turn token accounting). `req_bytes_last_total` = raw body byte
length of the turn's LAST provider request (the context size at the end of
the turn; text turn = its only request); this is the field that grows
monotonically across turns 1..16 per side and is asserted by the harness and
validator. Per-request segments are also printed in `REQ_SHAPE` lines
(`bytes= sys= tools= hist= env= n_tools= roles=`).

**completion_bytes** = UTF-8 bytes of the completion payload the mock actually
emits for that turn (summed over its requests): text delta content strings +
tool_calls id/name/arguments strings (NOT SSE framing). Replies are fixed so
completion bytes are identical on both sides.

**Token estimation rule** (same on both sides): `est_prompt_tokens =
ceil(req_bytes_total / 4)`, `est_completion_tokens = ceil(completion_bytes /
4)`, `est_total_tokens = est_prompt_tokens + est_completion_tokens`;
`cumulative_prompt_tokens` and `cumulative_total_tokens` are running sums over
turns 1..16.

**Per-turn JSONL record fields**: side, run, turn, kind, wall_ms, ttft_ms,
req_count, req_bytes_total, req_bytes_system, req_bytes_tools,
req_bytes_history, req_bytes_envelope, req_bytes_last_total, completion_bytes,
est_prompt_tokens, est_completion_tokens, est_total_tokens,
cumulative_prompt_tokens, cumulative_total_tokens, load, ts.

**Summary lines**: `ENV_ID ...` (node/bun/PI version, oir sha256+size,
big.txt sha256+size, prompt-set sha256), `WARM_START_ENV`, `WARM_START`,
`REQ_SHAPE` (per request roles/tools/bytes), `TURN`, `DAEMON_PROOF`,
`SERVE_STOP`, `PI_STDERR`, `MEDIAN` (per kind text/tool/all plus marginal
turn2..16), `TOTAL`, `DONE`.

**Cleanup**: the oir daemon is stopped with `oir serve stop` (untimed) and the
PI process is ended via stdin EOF + kill; temp trees are removed at the end of
each side. No daemon or node process leaks.

**Load discipline**: `load` (1-min loadavg) is captured when each record is
built and printed as `LOAD_BEFORE`/`LOAD_AFTER`; formal runs require load < 20
at every turn and both ends. The harness only RECORDS load and never aborts at
load >= 20 — the formal gate is enforced externally by `verify/check_raw.ts`
(any record with `load >= 20` fails) and `verify/check_meta.ts` (run
endpoints `load_before`/`load_after < 20`).