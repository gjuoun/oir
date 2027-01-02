# oir-220 multi-turn request-byte capture rig

`capture.ts` is the reproducible mock-SSE per-turn request-byte capture
rig for the OIR-220 retention change, `accept.sh` is the milestone verify
entry, and `system-baseline.json` is the frozen system/tools-section
baseline captured from the pre-change tree.

The metric is the combined multi-turn request-byte suite: text 8-turn total
+ tool 4-turn total (est. tokens = bytes / 4 on both sides, same estimator).
Pre-change handoff baseline: oir 66,512 + 852,640 = 919,152 B; PI 1.6.0
68,644 + 892,404 = 961,048 B. Target: combined <= 912,995 B (net win >= 5%
vs PI baseline) with neither scenario worse than PI (text <= 68,644,
tool <= 892,404).

## Run

Build a release binary first (or let `accept.sh` do it), then:

```bash
OIR_BIN=$CARGO_TARGET_DIR/release/oir bun docs/design/oir-220/bench/capture.ts
# optional PI side in the same window (PI 1.6.0 bundle runs under node >= 22.19):
SIDE=both PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  OIR_BIN=$CARGO_TARGET_DIR/release/oir bun docs/design/oir-220/bench/capture.ts
```

Milestone verify (creates the node_modules symlink in the mount and sets
CARGO_TARGET_DIR before calling):

```bash
ln -sfn <deps>/root/node_modules node_modules
CARGO_TARGET_DIR=/var/tmp/oir-220-target-$(basename "$PWD") \
  bash docs/design/oir-220/bench/accept.sh
# STRICT_TARGET=1 makes combined > 912995 fatal:
STRICT_TARGET=1 bash docs/design/oir-220/bench/accept.sh
```

`accept.sh` rebuilds a fresh release binary
(`RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no"
cargo build --release -p oir -Zbuild-std=std,panic_abort`), checks the
binary mtime against the newest source file (`apps/oir/src`, `crates`,
`Cargo.toml`, `Cargo.lock`), prints `OIR220_BIN ...` (sha256/size/mtime/
newest_source_mtime), runs `capture.ts` (SIDE=oir), compares every captured
request's system and tools sections with `system-baseline.json`, enforces
the per-scenario ceilings, runs `bash scripts/check.sh` (default 10 stages;
it never creates `node_modules` itself), runs
`docs/design/code-slim-199/bench/turn.ts`, and prints
`OIR220_COMBINED`, `OIR220_NET_WIN_PCT`, `OIR220_TARGET_HIT` and
`OIR220_ACCEPT_OK`. `OIR220_TARGET_HIT=no` is reported but non-fatal
unless `STRICT_TARGET=1`: the pre-change tree must still verify green.

## Env (capture.ts)

| env | meaning |
|---|---|
| `OIR_BIN` | oir release binary. Default `$CARGO_TARGET_DIR/release/oir`, else `<repo root>/target/release/oir`. |
| `PI_BIN` | PI CLI (`.js` bundle is run with `node`; an executable is spawned directly). Default `$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js`. |
| `SIDE` | `oir` \| `pi` \| `both`, default `oir`. |
| `SCENARIO` | `text` \| `tool` \| `all`, default `all`. |
| `TURNS_TEXT` | text scenario turns, default `8`. |
| `TURNS_TOOL` | tool scenario turns, default `4`. |
| `SESSION_ID` | session id on both sides, default `oir220`. |
| `CAPTURE_TIMEOUT_MS` | per spawned one-shot process, default `60000`. |

PI 1.6.0 is the main 口径; record any other version when set via `PI_BIN`.
No host absolute paths are hardcoded in the bench scripts: PI resolves from
`PI_BIN` or `$HOME`, temp trees use `mkdtemp` under the OS temp dir, and
the mock binds loopback `127.0.0.1` on an ephemeral port.

## Scenario structure and pinned fixtures

Both sides run one fresh temp tree per scenario: fresh mkdtemp HOME +
  config per scenario, and a pinned work dir `<tmpdir()>/oir-220-capture/work`
  (cleared and recreated per scenario; HOME stays random). The pinned work
  dir keeps the system prompt's trailing `<cwd>` section byte-identical
  across runs, which is what makes the `system_sha256` freeze gate
  stable; concurrent captures on one host must not share that work dir.

- **oir**: `HOME=<tmp>`, `OIR_CONFIG_DIR=<tmp>/cfg`,
  `<tmp>/cfg/config.json` = `{"model":"m","providers":{"p":{"api":"openai-compatible","base_url":"http://127.0.0.1:<port>/v1","api_key":"k"}},"models":{"m":{"provider":"p"}}}`.
  Each turn: `<OIR_BIN> -p <prompt> --output-format json -s oir220 --work-dir <tmp>/work`
  (cwd `<tmp>/work`, `COLUMNS=80`). After the scenario:
  `<OIR_BIN> serve stop` with the same `HOME`/`OIR_CONFIG_DIR` (untimed)
  before the tree is removed.
- **PI**: `HOME=<tmp>`, `PI_OFFLINE=1`, `COLUMNS=80`,
  `<tmp>/.pi/agent/models.json` = `{"providers":{"mock":{"baseUrl":"http://127.0.0.1:<port>/v1","api":"openai-completions","apiKey":"k","models":[{"id":"m"}]}}}`.
  Each turn: `node <cli.js> -p <prompt> --model mock/m --session-id oir220`
  (cwd `<tmp>/work`, identical flags every turn; no `--no-session`). PI has
  no daemon and reloads the session JSONL from disk per turn; the first
  invocation of a new session id warns on stderr but exits 0. PI multi-turn
  works because every turn is a fresh one-shot process with the same flags.

Both sides put the system prompt in `messages[0]` (role `system`) and tool
definitions in a top-level `tools` array — the wire is openai-compatible /
openai-completions SSE (`choices[].delta.content` or split
`choices[].delta.tool_calls`, finish chunk, usage-only chunk with
`choices: []`, `data: [DONE]`).

Fixtures are pinned in `capture.ts` (byte-identical across legs):

- Pattern `P = "abcdefghijklmnopqrstuvwxyz0123456789"`; `pad(prefix, n)`
  appends repeats of `P` then slices to exactly `n` chars.
- **text** (8 turns, one session, asserts 1 provider request/turn):
  prompt `t` = `pad("turn <t> question: ", 207)` (207 chars);
  reply `t` = `pad("reply <t> answer: ", 403)` (403 chars).
- **tool** (4 turns, one session, asserts 2 provider requests/turn):
  prompt `t` = `pad("turn <t> tool read: ", 207)` (207 chars);
  request 1 mock reply = tool call `read {"path":"big.txt"}` (args split
  across two delta chunks); request 2 mock reply = plain text reply `t`
  (403 chars, same generator as text).
- **big.txt**: deterministic 128 KiB file written in the work dir:
  1024 lines, each exactly 127 ASCII chars + `\n` (128 bytes/line =>
  131072 bytes = 128*1024). Line `i` (0-based 0..1023) =
  `pad("row-" + zero-padded 4-digit i + " ", 127)`. `capture.ts` asserts
  the file is exactly 131072 bytes.

## Capture line definitions

For every provider request the raw body is read with `req.text()` and one
machine-readable line is printed:

```
CAPTURE side=<s> scenario=<c> turn=<t> req=<r> req_bytes=<n> system_role=<role> system_chars=<n> tools_chars=<n> messages_chars=<n> system_sha256=<hex> tools_sha256=<hex>
```

- `req_bytes`: UTF-8 byte length of the raw HTTP request body.
- `system_role`: role of `messages[0]` (`system` or `developer`).
- `system_chars`: UTF-8 byte length of the `messages[0].content` string.
- `system_sha256`: sha256 hex of that content string (UTF-8 bytes).
- `tools_chars`: UTF-8 byte length of `JSON.stringify(body.tools)`
  (0 when `tools` is absent).
- `tools_sha256`: sha256 hex of that serialization (sha256 of `""` when
  absent).
- `messages_chars`: UTF-8 byte length of `JSON.stringify(body.messages)`
  (the full array, including `messages[0]`).

Per side x scenario a summary line is printed:

```
CAPTURE_TOTAL side=<s> scenario=<c> turns=<T> reqs=<n> total_bytes=<n> first_req_bytes=<n> last_req_bytes=<n> slope_bytes_per_turn=<n> first_to_last_delta=<n> est_tokens=<n> slope_est_tokens_per_turn=<n>
```

`total_bytes` sums all provider requests of the scenario; `first_req_bytes`
/ `last_req_bytes` are the first request of the first / last turn;
`slope_bytes_per_turn` is the linear least-squares slope over turn index
`0..T-1` vs that turn's first-request `req_bytes`; `first_to_last_delta`
is `last - first`. Estimator on both sides: estimated tokens = bytes / 4
(`est_tokens = round(total_bytes / 4)`,
`slope_est_tokens_per_turn = slope / 4`). The run ends with
`CAPTURE_DONE` (or `CAPTURE_FAIL` + non-zero exit on any assertion or
non-zero CLI exit).

## system-baseline.json

Captured from the pre-change tree (`relay/oir` main `327a4309a8f90f`).
Fields: `system_chars`, `system_sha256`, `system_role`, `tools_chars`,
`tools_sha256`, `source`, `version`, `note`. `accept.sh` fails unless
every captured request matches all four values (system + tools freeze), and
prints `OIR220_SYSTEM_SHA_MATCH=yes ...` / `OIR220_TOOLS_SHA_MATCH=yes ...`.

## Limitations

- Mock fixed replies cannot measure real re-read behaviour: a real model
  that needs the full tool output must issue follow-up paging `read`
  (`start_line`/`end_line`) or `bash grep` turns. The mock always replies
  with a fixed short final text, so the extra-turn cost of paging is not in
  these numbers; it is accounted for separately in
  `docs/design/oir-220/net-accounting.md` and left as a real-model / Mac
  re-measure item.
- The rig measures what the client sends to the provider (request bytes),
  not provider-side prompt-cache behaviour or model quality.
- Spill/preview retention changes under OIR-220 are measured in later legs
  by re-running this same rig on the changed binary; this leg records the
  pre-change baseline only.
- Numbers are comparable only within the same host/build/口径; binary
  identity (sha256/size/mtime + newest source mtime) is printed by
  `accept.sh` and recorded in `../before.md` / `../ab.md`.
