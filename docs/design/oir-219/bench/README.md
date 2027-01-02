# oir-219 PI turn bench

`pi-turn.ts` is the PI (@earendil-works/pi-coding-agent) adapter of the
code-slim-199 turn bench (`docs/design/code-slim-199/bench/turn.ts`): the same
mock SSE completions wire, the same three scenarios and the same per-scenario
provider request assertions (1 / 3 / 1), driven against the PI CLI instead of
the oir binary. See `../pi-discovery.md` for the discovery evidence, adapter
points A1..A10 and the scenario equivalence / 口径差 table, and
`../pi-baseline.md` for the recorded 1.6.0 and 1.12.0 baselines.

## Run

PI must be unpacked with `npm pack` (not globally installed), e.g. under
`$HOME/.oir/relay/oir/deps/pi-1.6.0` and `.../pi-1.12.0`:

```bash
PI_BIN=$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js \
  TURN_N=5 bun docs/design/oir-219/bench/pi-turn.ts
```

`node` >= 22.19 must be on `PATH` (PI runs under node; bun crashes on PI's
bundle). When `PI_BIN` ends in `.js` the adapter spawns
`node <PI_BIN> ...`; an executable `PI_BIN` is spawned directly.

## Env

| env | meaning |
|---|---|
| `PI_BIN` | PI CLI entrypoint. Default (when unset): `$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js`. |
| `OIR_BIN` | Used by the oir bench (`docs/design/code-slim-199/bench/turn.ts`), not by `pi-turn.ts`. Listed for the shared campaign test set. |
| `TURN_N` | Timed reps per scenario; default `5`. One warm-up rep per scenario runs first and is excluded. |
| `TURN_TIMEOUT_MS` | Per-run timeout in ms; default `30000`. A timed-out or non-zero-exit run aborts the bench. |

## What it does

- Local `Bun.serve` on `127.0.0.1` (ephemeral port, loopback only) serving the
  mock SSE completions wire: `content-type: text/event-stream`, chunks with
  `choices[].delta.content` or split `choices[].delta.tool_calls`, finish
  chunks, a usage-only chunk (`choices: []`), and `data: [DONE]`.
- Every rep gets a fresh temp `HOME` + `work` dir with `hello.txt` (`"hi\n"`),
  and `<HOME>/.pi/agent/models.json` configuring provider `mock`
  (`baseUrl http://127.0.0.1:<port>/v1`, `api openai-completions`,
  `apiKey k`, `models [{id:"m"}]`). Spawn env sets `HOME=<temp>`,
  `PI_OFFLINE=1`, `COLUMNS=80`, stdin ignored, cwd=`<temp>/work`.
- Scenarios:
  - `text`: `-p "hi" --model mock/m --no-session`, 1 provider request.
  - `tool`: `-p "read hello twice" --model mock/m --no-session`, 3 provider
    requests (read tool call, read tool call, final text).
  - `long_history`: 15 untimed setup turns with `--session-id turnbench`,
    then a timed 16th turn in the same session; timed turn asserts 1 request.
- Timer covers spawn -> process exit; median over `TURN_N` reps.
- Output: one `TURN scenario=<name> median_ms=<x> n=<N> runs_ms=<...>` line
  per scenario (`text`, `tool`, `long_history`) and a final `TURN_DONE` line.

## Portability

No host-specific absolute paths appear in `bench/*.ts` or this README: PI is
resolved from `PI_BIN` or `$HOME`, temp trees are created with `mkdtemp`
under the OS temp dir, and the mock server binds only `127.0.0.1`.
