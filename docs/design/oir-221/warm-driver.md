# OIR-221 warm-driver discovery (先发现后定版)

Date (UTC): 2027-01-02. Host: baihu (Linux x86_64, 10-user shared host).
Runtime: node v24.24.0, bun 1.3.14, rustc 1.100.0
(`1.100.0-x86_64-unknown-linux-gnu`), oir `oir 0.0.16`
(sha256 `170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`,
size `3607720` bytes, built in this leg with the 219 flags:
`CARGO_TARGET_DIR=/tmp/oir-221-target-oir-221-leg-01 RUSTC_BOOTSTRAP=1
RUSTFLAGS="-Zlocation-detail=none -C force-unwind-tables=no" cargo build
--release -p oir -Zbuild-std=std,panic_abort`, `Finished release in 2m 01s`,
`BUILD_RC=0`, binary mtime `2027-01-02 14:03:19 UTC`), PI 1.6.0
(`/home/jun/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js`).

## 1. PI 1.6.0 — persistent interactive path EXISTS: `--mode rpc`

Conclusion: PI 1.6.0 has a usable persistent rpc driver. **Chosen path:
ONE long-lived `node cli.js --mode rpc --model mock/m --session-id warmbench`
process** (node >= 22.19 mandatory — bun crashes on PI's bundle, see 219
pi-discovery §2), newline-delimited JSON on stdin/stdout, same session across
prompts. No fallback (per-turn cold `-p` process) is needed.

Source evidence: `--mode rpc` (`--help`: `--mode <mode> Output mode: text
(default), json, or rpc`) is handled by `runRpcMode` in
`package/dist/bundle/chunks/chunk-KSDI5FD4.js` (offset 2454375): stdin JSON
lines are parsed by `handleInputLine`, dispatched by `handleCommand`; stdout
gets `output(serializeJsonLine(...))` for session events plus
`{id,type:"response",command,success,data|error}` replies. The provider/wire
is the 219 mock setup: temp `HOME=<dir>` with `<dir>/.pi/agent/models.json`
(`providers.mock = {baseUrl: http://127.0.0.1:<port>/v1, api:
"openai-completions", apiKey: "k", models: [{id:"m"}]}`), `PI_OFFLINE=1`,
cwd `<dir>/work`, `COLUMNS=80`.

### 1.1 Protocol (verbatim from probe `/tmp/oir221-probe/tr.ts`, 2 prompts in one process)

Startup: no handshake / ready event; startup work (config/models load, session
open) happens before the rpc loop attaches to stdin. The harness measures
warm-start untimed by sending `get_state` immediately and waiting for its
response (stdin is pipe-buffered until the loop starts):

```
STDIN  {"type":"get_state","id":"warm0"}
STDOUT +594ms {"id":"warm0","type":"response","command":"get_state","success":true,"data":{"model":{"id":"m","name":"m","api":"openai-completions","provider":"mock","baseUrl":"http://127.0.0.1:38459/v1",...},"sessionFile":".../sessions/--tmp-...-work--/2027-01-02T14-05-44-382Z_warmbench.jsonl","sessionId":"warmbench","messageCount":0,...}}
```

Prompt issue (command schema: `{"type":"prompt","id":<any>,"message":"<text>"}`):

```
STDIN  {"type":"prompt","id":"req_1","message":"hi"}
STDOUT +600ms {"id":"req_1","type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}
STDOUT +600ms {"type":"agent_start"}
STDOUT +600ms {"type":"turn_start"}
STDOUT +600ms {"type":"message_start","message":{"role":"system","content":"",...,"toolsAdded":[{"name":"read",...},{"name":"bash",...},...]}}
STDOUT +601ms {"type":"message_start","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1798898744489}}
STDOUT +601ms {"type":"message_end","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1798898744489}}
STDOUT +682ms {"type":"message_start","message":{"role":"assistant","content":[{"type":"text","text":"reply-1"}],"api":"openai-completions","provider":"mock","model":"m","usage":{...},"stopReason":"pending",...}}
STDOUT +690ms {"type":"message_update","usage":{...},"assistantMessageEvent":{"type":"text_start","contentIndex":0}}
STDOUT +690ms {"type":"message_update","usage":{...},"assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"reply-1"}}
STDOUT +690ms {"type":"message_update","usage":{...},"assistantMessageEvent":{"type":"text_end","contentIndex":0,"content":"reply-1"}}
STDOUT +690ms {"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"reply-1"}],"usage":{"input":3,"output":2,...,"totalTokens":5},...,"stopReason":"stop","responseId":"cb","durationMs":52}}
STDOUT +691ms {"type":"turn_end","message":{...},"toolResults":[]}
STDOUT +691ms {"type":"agent_end","messages":[...],"willRetry":false}
STDOUT +692ms {"type":"agent_settled","aborted":false}
```

(Elisions: the system `message_start/message_end` and `agent_end.messages`
lines are ~6 KB and shown abbreviated as literal single JSON lines in the raw
probe log; `...` elisions also appear in the `get_state` response line, the
assistant `message_start`/`message_end` lines above, and in the §2 transcript
below. All lines are verbatim-with-elisions: no field value was altered, only
`...` elisions inserted/abbreviated.)

Turn-complete signal: the per-run `agent_end` is followed by `agent_settled
{"type":"agent_settled","aborted":false}`; the harness treats `agent_settled`
received after `agent_end` as "this turn's final reply is complete / ready for
the next prompt" (the `prompt` response ack `disposition:"started"` is only an
ack, NOT completion). Final reply text is in the assistant `message_end`
`message.content`.

Tool call handling (one tool prompt, second stdin line in the SAME process;
the mock answers request #1 with `delta.tool_calls` `read {path:"hello.txt"}`
and request #2 with text):

```
STDIN  {"type":"prompt","id":"req_2","message":"read hello"}
STDOUT +694ms {"id":"req_2","type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}
STDOUT +694ms {"type":"agent_start"}
STDOUT +701ms {"type":"message_start","message":{"role":"assistant","content":[{"type":"toolCall","id":"call_1","name":"read","arguments":{"path":"h"}}],..."stopReason":"pending"}}
STDOUT +702ms {"type":"message_update","assistantMessageEvent":{"type":"toolcall_start","contentIndex":0,"id":"call_1","toolName":"read"}}
STDOUT +702ms {"type":"message_update","assistantMessageEvent":{"type":"toolcall_delta","contentIndex":0,"delta":"{\"path\":\"h"}}
STDOUT +702ms {"type":"message_update","assistantMessageEvent":{"type":"toolcall_delta","contentIndex":0,"delta":"ello.txt\"}"}}
STDOUT +702ms {"type":"message_update","assistantMessageEvent":{"type":"toolcall_end","toolCall":{"type":"toolCall","id":"call_1","name":"read","arguments":{"path":"hello.txt"}}}}
STDOUT +702ms {"type":"message_end","message":{"role":"assistant","content":[{"type":"toolCall","id":"call_1","name":"read","arguments":{"path":"hello.txt"}}],...,"stopReason":"toolUse","rawStopReason":"tool_calls","durationMs":7}}
STDOUT +703ms {"type":"tool_execution_start","toolCallId":"call_1","toolName":"read","args":{"path":"hello.txt"}}
STDOUT +713ms {"type":"tool_execution_end","toolCallId":"call_1","toolName":"read","result":{"content":[{"type":"text","text":"hi\n"}],"structuredContent":"hi\n"},"isError":false,"durationMs":5}
STDOUT +713ms {"type":"message_start","message":{"role":"toolResult","toolCallId":"call_1","toolName":"read","content":[{"type":"text","text":"hi\n"}],"isError":false,"durationMs":5}}
STDOUT +713ms {"type":"message_end","message":{"role":"toolResult",...}}
STDOUT +714ms {"type":"turn_start"}
STDOUT +719ms {"type":"message_start","message":{"role":"assistant","content":[{"type":"text","text":"reply-3"}],...}}
STDOUT +720ms {"type":"message_end",... "content":[{"type":"text","text":"reply-3"}], "stopReason":"stop"}
STDOUT +721ms {"type":"agent_end","messages":[...]}
STDOUT +721ms {"type":"agent_settled","aborted":false}
# turn2 reqs=[{"n":1,"bytes":5326,"roles":"system,user"},{"n":2,"bytes":5431,"roles":"system,user,assistant,user"},{"n":3,"bytes":5639,"roles":"system,user,assistant,user,assistant,tool"}]
# stderr="Warning: No project session found with id 'warmbench'; creating a new session with that id.\n"
```

So: PI executes its built-in `read` itself inside the SAME prompt (one tool
prompt = 2 provider requests), and the second consecutive prompt in the same
process/session carries turn 1 in its request history (request roles
`system,user,assistant,user` — proof of same-session continuity). Startup
warning on stderr is benign (session `warmbench` created on turn 1).

### 1.2 Rejected / abandoned PI paths

- **`-p`/`--print` per turn (cold process)** — abandoned for this milestone:
  that is the 219 cold 口径 where node startup (~0.5–0.6 s per process)
  dominates every turn. Kept only as the documented fallback if rpc were
  unusable.
- **`--mode json` with `-p`** — rejected: structured output but still a fresh
  cold node process per prompt; same startup dominance.
- **Interactive pty mode** — rejected: ANSI/TUI rendering, no structured
  turn-complete marker, fragile screen scraping; `--mode rpc` gives clean
  JSON lines over pipes.
- **PI SDK (`createAgentSession` etc. from the bundle / `RpcClient`)** —
  rejected: requires importing PI's internal bundle from a wrapper node
  process (extra layer, not the CLI path users run); raw JSON-line rpc needs
  no wrapper and is exactly what `RpcClient` speaks (`send` writes
  `{...command,id}` lines, `waitForIdle` listens for `agent_settled` — see
  chunk-KSDI5FD4.js RpcClient).
- **PI 1.12.0** — not probed in this leg: 1.6.0 matches Jun's Mac and its rpc
  mode works end-to-end. 1.12.0 only adds `--agent-dir` (219 pi-discovery
  §3); the rpc flags used here (`--mode rpc --model mock/m --session-id`) are
  common to both.
- Fallback (not used): if rpc had failed, measure per-turn cold process and
  subtract the startup segment via first-token timestamps; limits: node
  startup + config/session load noise cannot be cleanly separated from turn
  work and PI would pay a process start every turn while oir does not — we
  did NOT need this because rpc works.

## 2. oir — warm daemon session path

Chosen path: pre-start the per-config-dir daemon once **untimed** with
`oir serve start`; then drive every turn with a **fresh Rust CLI client
process** `oir -p <prompt> --output-format json -s warmbench` against that
daemon. Required env/args: `HOME=<temp dir>`, `OIR_CONFIG_DIR=<temp>/cfg`
(`config.json` with `model:"m"`, provider `p` `api:"openai-compatible"`,
`base_url` mock, `models.m.provider:"p"`), cwd `<temp>/work`, `COLUMNS=80`,
`-s warmbench`. Raw transcript (`/tmp/oir221-probe/oir-warm.log`, fresh temp
HOME `/tmp/oir221-oir-warm-aS6C0b`, mock answers every request with text):

```
HOME=/tmp/oir221-oir-warm-aS6C0b
$ oir "serve" "start"
rc=0 ms=5.97 stdout="daemon started pid=1035272 socket=/tmp/oir221-oir-warm-aS6C0b/cfg/daemon.sock version=0.0.16"
$ oir "serve" "status"
rc=0 ms=1.35 stdout="daemon running pid=1035272 socket=/tmp/oir221-oir-warm-aS6C0b/cfg/daemon.sock version=0.0.16\ndaemon.json pid=1035272 port=44285 socket=/tmp/oir221-oir-warm-aS6C0b/cfg/daemon.sock version=0.0.16 started_at=1798898732 registry=..."
$ oir "-p" "hi" "--output-format" "json" "-s" "warmbench"
rc=0 ms=21.08 stdout="{\"type\":\"result\",\"session_id\":\"warmbench\",\"model\":\"m\",\"model_name\":\"m\",\"stop_reason\":\"end_turn\",\"is_error\":false,\"error\":null,\"result\":\"reply-1\",\"steps\":1,\"stats\":{...},\"usage\":{\"input_tokens\":3,\"output_tokens\":2,...}}"
$ oir "serve" "status"
rc=0 ms=1.52 stdout="daemon running pid=1035272 socket=/tmp/oir221-oir-warm-aS6C0b/cfg/daemon.sock version=0.0.16..."
$ oir "-p" "second turn" "--output-format" "json" "-s" "warmbench"
rc=0 ms=7.94 stdout="{\"type\":\"result\",\"session_id\":\"warmbench\",...,\"result\":\"reply-2\",...}"
$ oir "serve" "status"
rc=0 ms=1.40 stdout="daemon running pid=1035272 ..."
REQS=[{"n":1,"bytes":5567,"roles":"system,user","tools":1},{"n":2,"bytes":5648,"roles":"system,user,assistant,user","tools":1}]
$ oir "serve" "stop"
rc=0 ms=2.59 stdout="daemon stopped pid=1035272 socket=/tmp/oir221-oir-warm-aS6C0b/cfg/daemon.sock"
```

Evidence: the daemon pid stays `1035272` across both separate CLI
invocations (no respawn), both invocations report
`session_id:"warmbench"`, and request #2 from the second CLI process carries
turn 1 in its history (`roles:"system,user,assistant,user"`). The harness
checks this pid proof once before turn 1 and once after turn 16, spanning all
16 turns (`DAEMON_PROOF pid_before=pid_after same=true status="..."`,
warm-turn.ts:354-358).
Session state lives in `<OIR_CONFIG_DIR>/oir.db`; `-p` pins the session with
`-s <id>` (session created on turn 1). `--output-format json` prints only the
terminal `{"type":"result",...}` line; `stream-json` would print intermediate
lines.

Alternatives considered for oir:
- **Daemon HTTP API** — rejected: the HTTP surface is GET-only observation
  (cannot start turns); turns go over the unix socket
  (`<OIR_CONFIG_DIR>/daemon.sock`).
- **Interactive REPL piped stdin** (`oir` without `-p`) — rejected: stdout
  framing/ANSI mixed, no per-turn structured result/exit boundary per turn;
  `-p` per turn gives a clean per-turn process boundary.
- **Embedded SDK / library** — rejected: would require product-code change
  (forbidden) and would not measure the shipped CLI path.
- **Plain one-shot `-p` with implicit prespawn** — that is the 219 cold
  path (client pays daemon spawn on the first turn); here the daemon is
  pre-started untimed so every turn is warm.

## 3. 口径差 (declared, not hidden)

- **Resident form differs by design (this is what the milestone measures):**
  PI side = ONE persistent node process in `--mode rpc` (session + model +
  HTTP client live in that process; a prompt is a stdin JSON line, the turn
  completes at `agent_settled`). oir side = a warm daemon process holding the
  session and runtime, plus a fresh per-turn **Rust CLI client** process
  (`oir -p ... --output-format json -s <id>`) that connects over the unix
  socket, runs the turn and exits. So oir's wall_ms includes per-turn CLI
  process start + config load + socket connect + exit; PI's wall_ms includes
  no process start but is bounded by PI's own turn machinery (the model call
  is the real mock HTTP request in both cases).
- **t0/t1 definitions:** oir wall_ms = before CLI spawn -> CLI process exit
  (prompt issued before spawn); PI wall_ms = stdin prompt line write ->
  `agent_settled` received; both ttft_ms = prompt issue -> mock server
  timestamp of the FIRST delta chunk write (content or tool_calls) of the
  turn's first provider request. Mock is zero latency -> TTFT measures the
  pre-model path.
- **Excluded from timing on both sides (untimed warm-start):** oir `oir serve
  start` (daemon spawn until ready, ~4–6 ms; measured 6.11 / 6.08 / 4.10 ms in
  the leg-01 smoke + formal run1/run2 and 4.01 ms in the leg-03 smoke re-run)
  and `oir serve stop`/`status`; PI `node cli.js --mode rpc` process start
  until the first `get_state` response (~515–580 ms, includes node boot +
  config/models load; measured 575.14 ms in leg-01 smoke, 547.30 ms in the
  leg-03 smoke re-run and 571.36 / 550.18 ms in formal run1 / run2 — the
  ~515–580 ms range includes all measured values).
- **Turn-1 session/warm asymmetry (declared):** for oir, session creation
  happens on turn 1 and is NOT excluded — `oir serve start` stays lazy
  (`apps/oir/src/client/daemon/preload.rs:6`,
  `apps/oir/src/client/daemon/server.rs:120-122`), so the first request on
  turn 1 pays the store/config preload. For PI, the session is opened BEFORE
  the rpc loop attaches to stdin (`runRpcMode` enters with
  `runtimeHost.session`; stderr warns `No project session found ...
  creating a new session`), i.e. PI's session open is prepaid inside PI's
  untimed warm-start. So "session created on turn 1, not excluded" holds
  strictly for oir; this asymmetry affects TURN 1 ONLY — marginal turn2..16
  medians (turn 1 excluded) and all per-kind/cumulative metrics are unaffected
  in interpretation.
- **Request segmentation (true partition):** per request `req_bytes_total` =
  raw body bytes; `req_bytes_tools` = bytes of `JSON.stringify(body.tools)`
  (0 if absent); `req_bytes_system` = bytes of `JSON.stringify(messages[0])`
  when role system|developer else 0; `req_bytes_history` = bytes of the
  remaining messages JSON; `req_bytes_envelope` = total - system - tools -
  history (per request, asserted >= 0; model/stream/stream_options etc.).
  Per turn, all four segments and total are SUMMED over the turn's provider
  requests (1 text / 2 tool), so system + tools + history + envelope == total
  exactly (no plug; carried context is billed once per request).
  `req_bytes_last_total` = raw body byte length of the turn's LAST provider
  request (context size at end of turn) — the field that grows monotonically
  across turns 1..16 per side. PI's requests carry PI's own system prompt
  (`sections`) + 4 tools; oir's carry its own system prompt + 1 tool — raw
  bytes/token estimates differ by design, request COUNT (1/2 per turn, 24 per
  session) is identical and asserted. Per-request segments appear in the
  harness `REQ_SHAPE` lines.
- **Token estimate:** `ceil(bytes/4)` applied identically to both sides;
  completion_bytes = UTF-8 bytes of the completion payload strings actually
  emitted (content deltas + tool_calls id/name/arguments); replies are fixed so
  completion bytes are identical on both sides.
- **Load:** 1-min loadavg recorded per turn and at run ends; formal timing
  runs require load < 20. Formal runs (leg-02): load 7.71 before/after; smoke
  run (leg-03 re-run, see `smoke.md`): load 8.74 before/after.