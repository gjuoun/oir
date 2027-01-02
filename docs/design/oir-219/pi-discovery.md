# PI discovery & adapter notes (oir-219)

Date: 2027-01-02 (baihu, Linux x86_64, node v24.24.0, npm 11.21.3, bun 1.3.14).

## 1. PI is not preinstalled on baihu (evidence)

There is no pi binary and no agent config dir on this host — PI is not installed / 未预装:

```
$ command -v pi; echo $?        # PATH=/opt/mise.../node/24.24.0/bin:/home/jun/.local/bin:/usr/local/bin:/usr/bin:/bin
(no output)
1
$ command -v pi-headless; echo $?
(no output)
1
$ ls -ld ~/.pi
ls: cannot access '/home/jun/.pi': No such file or directory        # rc=2
$ npm ls -g --depth=0
/opt/mise/installs/node/24.24.0/lib
├── corepack@0.37.0
└── npm@11.21.3
$ find /home/jun/.local /home/jun/.npm-global /usr/local/bin -maxdepth 4 \( -name 'pi' -o -name 'pi-coding-agent' -o -name 'pi-headless' \)
(no output)
```

So `which pi` is empty and `~/.pi` does not exist.

## 2. Install (npm pack + extract, NOT global)

Both versions are unpacked side by side under `/home/jun/.oir/relay/oir/deps` (no global
install, no `node_modules` needed; the package is a self-contained bundle):

```bash
mkdir -p /tmp/oir219-pack && cd /tmp/oir219-pack
npm pack @earendil-works/pi-coding-agent@1.6.0
npm pack @earendil-works/pi-coding-agent@1.12.0
for v in 1.6.0 1.12.0; do
  mkdir -p /home/jun/.oir/relay/oir/deps/pi-$v
  tar xzf earendil-works-pi-coding-agent-$v.tgz -C /home/jun/.oir/relay/oir/deps/pi-$v
done
```

Resulting entrypoint (both versions): `.../pi-<ver>/package/dist/bundle/cli.js` — a 160-byte
shim that calls `createRequire(import.meta.url)("./cli-runtime.js")` and loads the bundled
chunk files from `dist/bundle/chunks/`.

### Version strings and sizes (measured on baihu)

| item | 1.6.0 (main口径, matches Jun Mac) | 1.12.0 (secondary口径) |
|---|---|---|
| `node dist/bundle/cli.js --version` | `1.6.0` | `1.12.0` |
| package.json `version` | `1.6.0` | `1.12.0` |
| `engines.node` | `>=22.19.0` | `>=22.19.0` |
| `bin` | `{"pi":"dist/bundle/cli.js"}` | `{"pi":"dist/bundle/cli.js"}` |
| tgz (bytes) | 7,965,591 (7.6 MB / 8.0 MB npm-report) | 8,189,975 (7.8 MB / 8.2 MB npm-report) |
| unpacked (bytes) | 24,815,212 (24.8 MB) | 25,752,361 (25.8 MB) |
| `dist/` (bytes) | 19,962,188 (~19.0 MB) | 20,751,034 (~19.8 MB) |
| `dist/bundle/` (bytes) | 10,030,716 (~9.6 MB) | 10,386,226 (~9.9 MB) |
| largest bundle chunk | 2,623,685 B | 2,666,464 B |
| files | 1328 | 1359 |
| host node / npm / bun | v24.24.0 / 11.21.3 / 1.3.14 | same |

### Runtime: node >= 22.19 is REQUIRED; bun crashes

`package.json` `engines.node >= 22.19.0`, host node v24.24.0 satisfies it. Running the
bundle with bun fails on both versions:

```
$ bun dist/bundle/cli.js --version
TypeError: webidl.util.markAsUncloneable is not a function. (In 'webidl.util.markAsUncloneable(this)', 'webidl.util.markAsUncloneable' is undefined)
(exit 1)
```

## 3. Entrypoint flags (from `--help`, identical core in both versions)

```
-p, --print          Non-interactive mode: process prompt and exit
--mode <mode>        Output mode: text (default), json, or rpc
--provider <name>    Provider to search for --model (requires --model)
--model <pattern>    Model pattern or ID (supports "provider/id" and optional ":<thinking>")
--session-id <id>    Use the current directory's existing session with the ID, creating it otherwise
--session <path|id>  Open a session by file path or full/partial ID
--session-dir <dir>  Directory for session storage and lookup
--no-session         Don't save session (ephemeral)
--no-tools, -nt      Disable all tools by default (built-in and extension)
--offline            Disable startup network operations (same as PI_OFFLINE=1)
--system-prompt <text> / --append-system-prompt <text>
```

Flag-set diff between the two versions: 1.12.0 adds `--agent-dir <dir>`; 1.6.0 has only the
`PI_CODING_AGENT_DIR` env var (and `HOME`-relative `~/.pi/agent`). The bench actually passes
`-p`, `--model`, `--no-session` and `--session-id`; the other two are used through their
default / env equivalents: `--mode` is **not** passed (default `text` output) and offline is set
via env `PI_OFFLINE=1` (equivalent to `--offline`). All of these flags/env forms exist in both
versions (`--mode` and `--offline` are present in both `--help` outputs if passed explicitly).

Entry command used by the adapter (node is mandatory; `PI_BIN` ending in `.js` is spawned via
`node`, an executable `PI_BIN` is spawned directly):

```
node <pkg>/dist/bundle/cli.js -p "<prompt>" --model mock/m [--no-session | --session-id turnbench]
```

## 4. Provider config: `models.json` exact schema

Agent dir defaults to `~/.pi/agent` (`PI_CODING_AGENT_DIR` overrides; 1.12.0 also
`--agent-dir`). Each rep writes `<HOME>/.pi/agent/models.json`:

```json
{
  "providers": {
    "mock": {
      "baseUrl": "http://127.0.0.1:<port>/v1",
      "api": "openai-completions",
      "apiKey": "k",
      "models": [{ "id": "m" }]
    }
  }
}
```

- `providers` is a map keyed by provider ID; a non-built-in ID (like `mock`) adds a provider
  that needs `baseUrl` and `api`.
- `api: "openai-completions"` selects the OpenAI chat-completions wire (`POST
  <baseUrl>/chat/completions`, body `model: "m"`, `Authorization: Bearer k`).
- `apiKey` = literal string (also supports `$NAME`/`${NAME}` env interpolation or
  `!command`); no `auth.json` or OAuth login is required.
- `models: [{ "id": "m" }]` registers model id `m`, addressed on the CLI as
  `--model mock/m`. `settings.json` (`defaultProvider`/`defaultModel`) is optional; the CLI
  `--model` flag was used instead.
- `PI_OFFLINE=1` (env, equivalent to `--offline`) disables startup network activity (model
  catalog refresh / version check); the mock is loopback HTTP only.
- Isolation: `HOME=<temp dir>` alone is enough to point PI at the temp `models.json` (real
  `~/.pi` never touched); `PI_CODING_AGENT_DIR` is the explicit alternative.

## 5. Adapter points A1..A10 (pi-turn.ts vs code-slim-199 turn.ts)

- **A1 node runtime**: `PI_BIN` ending in `.js` is executed as `node <PI_BIN>`; bun crashes on
  PI's bundle (see §2), node >= 22.19 (host v24.24.0). Executable `PI_BIN` is spawned directly.
- **A2 non-global unpack**: default `PI_BIN` resolves to
  `$HOME/.oir/relay/oir/deps/pi-1.6.0/package/dist/bundle/cli.js` (no host absolute paths,
  no global install, no `node_modules`).
- **A3 one-shot CLI**: `-p <prompt>` (`--print`), default `--mode text`; non-zero exit aborts
  the bench; stdout is plain text (not JSON like oir's `--output-format json`).
- **A4 model selection**: `--model mock/m` (provider/id) on every invocation; no settings.json.
- **A5 provider config**: per rep write `<HOME>/.pi/agent/models.json` with provider `mock`
  (`baseUrl http://127.0.0.1:<port>/v1`, `api openai-completions`, `apiKey k`,
  `models [{id:'m'}]`) instead of oir's `config.json`.
- **A6 offline**: env `PI_OFFLINE=1` on every spawn; mock SSE stays on loopback.
- **A7 sessions**: `text`/`tool` pass `--no-session` (ephemeral); `long_history` passes
  `--session-id turnbench` on all 15 setup turns and the timed 16th turn, so PI creates and
  reloads its session JSONL from the temp HOME. No `oir serve stop` equivalent: PI has no
  daemon, cleanup is just removing the temp tree.
- **A8 env/cwd**: `HOME=<temp dir>`, `PI_OFFLINE=1`, `COLUMNS=80`, stdin ignored,
  cwd=`<temp dir>/work` containing `hello.txt` (`"hi\n"`).
- **A9 timer/timeout**: spawn -> exit monotonic timer (`performance.now()`), per-run
  `TURN_TIMEOUT_MS` (default 30000), process killed on timeout, 1 warm-up rep per scenario
  excluded, `TURN_N` timed reps (default 5), median reported.
- **A10 mock wire**: same `Bun.serve` mock SSE completions wire — `content-type:
  text/event-stream`, `choices[].delta.content` / `choices[].delta.tool_calls` split across 2
  deltas, finish_reason `stop`/`tool_calls`, usage-only chunk `choices: []`, `data: [DONE]`.
  Provider request counters reset before the timed run and asserted 1 / 3 / 1.

## 6. Three-scenario protocol equivalence / 口径差 table

| scenario | model calls | provider requests asserted | PI path (pi-turn.ts) | oir path (turn.ts) | equivalence / 口径差 |
|---|---|---|---|---|---|
| `text` | 1 | 1 | fresh temp HOME+work, cold `node cli.js -p "hi" --model mock/m --no-session`, 1 SSE request | fresh temp HOME+cfg+work, one-shot oir binary (may leave daemon), 1 SSE request | Same mock SSE wire and request count; PI body carries its own system prompt + tool schema (larger request body), and pays cold node startup, so absolute ms are **不可比** across implementations |
| `tool` | 3 | 3 | same cold node process handles tool loop: read tool call, read tool call, final text; 3 SSE requests | same 3 requests in one oir process | Same wire + same 3 requests; PI executes its built-in `read` tool on `hello.txt`; request count asserted 3 |
| `long_history` | 16 (15 untimed + 1 timed) | 1 (timed turn) | 15 setup turns each a separate cold `node cli.js -p ... --session-id turnbench` process writing/updating the session file; timed 16th turn is another cold node process that loads the session JSONL from disk before its single request | 15 setup turns in one session, timed 16th turn may hit a warm daemon for that temp HOME (see turn.ts caveat) | **PI 无 daemon**: long_history 每次都是冷 node 进程 + session 文件加载，而 oir 可能走 warm daemon；mock wire 相同、timed turn 请求数都为 1 |

Summary of 口径差:
- Mock SSE wire is identical between the two benches (same chunk shapes, usage chunk, `[DONE]`).
- Request counts are identical per scenario: 1 / 3 / 1.
- PI requests carry PI's own built-in system prompt and tool definitions (oir carries its own
  config/prompt), so request bytes and prompt tokens differ, but the request count is equal.
- PI has no daemon: every PI turn (including each long_history setup turn and the timed 16th)
  is a cold node process; long_history on PI also includes loading the session file from disk.
  oir's long_history can hit a warm daemon. Therefore the numbers are only comparable within
  the same host/load/adapter, and cross-implementation absolute milliseconds are 不可比.
