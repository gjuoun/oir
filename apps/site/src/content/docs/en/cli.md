---

title: CLI reference
description: Print mode (-p), all flags, subcommands, output formats, exit codes, and interactive mode.
order: 11
section: config
---

# CLI reference

`oir` is built for **print mode** (`-p` / `--print`): run one turn, emit output according to `--output-format`, and exit — ideal for scripts, pipes, and upstream agents. Omitting `-p` enters the interactive loop by default. Every prompt run goes through the lightweight local daemon; `oir session ...` manages and controls sessions, and `oir serve` controls the daemon.

## Usage

```text
oir [OPTIONS] [PROMPT...]
oir session list
oir session show <ID>
oir session steer <ID> <TEXT...>
oir session queue <ID> <TEXT...>
oir session stop <ID>
oir serve <start|stop|restart|status|list>
oir init
oir peers
oir ui
```

`PROMPT` is positional (multiple positional tokens are joined with spaces); `-` reads stdin.

- `oir -p` (print mode): the core workflow — run one turn and exit instead of entering the loop. Supports `--output-format text|json|stream-json` and `--prompt-file`. Follow-up turns woken by background jobs continue in the same `-p` run and **each wake round emits its own result line** (`json` one per round, `stream-json` per-round events then a result line, `text` prints each round); an early `end_turn` with live jobs still fires stop hooks and `turn_end` notifications, while a `poll_limit` turn fires only `turn_end` (no stop hooks).
- `oir init`: non-interactively writes a template config with placeholder values to `config.json` in the config directory and prints its path (for agents and scripts); fill in the API key and model per the [Configuration guide](/docs/configuration/) afterwards. With a provider/model already configured it changes nothing and reports the existing config.

Every run starts a new session by default. `-c` / `--continue` continues the most recent session for the current directory (creating one when there is none); `-s/--session <id>` resumes that session or creates it with that id, and `--session` without an id starts a new session; `--work-dir <path>` sets the cwd for the run (session cwd and prompt/tool cwd).

## Print-mode examples

```bash
# Plain text output (default)
oir -p "Summarize the layout of this repository"

# Structured JSON result (for scripts and upstream agents)
oir -p --output-format json "Inspect this directory and summarize it"

# Streaming JSON events plus final result line
oir -p --output-format stream-json "Find unused config keys"

# Prompt from a file or stdin (16 MiB cap)
oir -p --prompt-file task.md
echo "Fix the compile error" | oir -p --prompt-file -
```

## Install script and platforms

- `OIR_RELEASES_URL=...`: overrides the release base URL. Default `https://github.com/gjuoun/oir/releases`.
- Uninstall: `curl -fsSL https://oir.qqntt.com/install.sh | sh -s -- --uninstall` stops the daemon first, then removes `~/.local/bin/oir` (honours `OIR_INSTALL_DIR`). Config and session data stay in `~/.oir/profile/default` (other profiles live under `~/.oir/profile/<profile>`); delete them yourself if you want a clean slate.
- Windows x64: skip the POSIX install script. Download `oir-windows-x64.exe` from GitHub Releases and put it on your PATH. On Windows the daemon talks over a named pipe (`\\.\pipe\oir-<hash>`) and creates no socket file. Shell tools need `sh` on PATH, for example Git Bash or MSYS2.
## Daemon mode

Every prompt run goes through the lightweight local daemon (~2 MB idle RSS), isolated per config directory (each config directory has its own daemon) and reached over a local Unix domain socket (a named pipe on Windows; same protocol). See [Config location and schema](/docs/config-location/) for config directory resolution and the daemon's socket/pid/log file locations. `--version` and `--help` are handled locally (exit codes: help/version 0, usage errors 2).

- The first call auto-spawns the daemon; later calls reuse the same process. Concurrent first calls serialize startup on `daemon.lock` in the config directory, so only one daemon binds the socket and the rest reuse the ready daemon. When the daemon is absent, a previous run left a stale socket, or a `Run` request detects a binary upgrade version mismatch, the client cleans up and restarts it (only `Run` requests carry version info and retry once automatically; control subcommands and `serve` skip version checks).
- The daemon stays resident until explicitly stopped; there is no idle auto-exit. Use `oir serve <start|stop|restart|status|list>` to control or inspect it: `start` spawns the daemon (or reports the running one) and prints pid/socket once ready; `stop` makes the daemon flush every store, exit, and waits for the socket and pid file to disappear; `restart` stops then starts; `status` / `list` print running state, pid, socket path, and the CLI binary's compiled-in version (not queried from the running daemon), plus the global registry entry from `~/.oir/daemon.json` (pid/port/socket/version/started_at and the registry path) when one is present. `serve` loads no config and locates the daemon by config directory only.
- `oir ui` (needs a `--features ui` build, i.e. an `oir-ui-*` release asset): auto-starts the current profile's daemon when it is not running, prints the loopback panel URL carrying a `#token=` fragment, and opens it in the default browser. The panel is read-only (GET + SSE); you can also open the page and hand-fill the daemon URL and token to connect. A plain binary reports the missing `ui` feature on `oir ui` and exits 1. See the Web panel section of [HTTP and SSE read-only API](/docs/http-api/).
- The daemon also serves a read-only HTTP+SSE API on `127.0.0.1` (OS-assigned port; the token lives in `~/.oir/daemon.json` and in the config directory's `daemon.json`, or set it with `OIR_API_TOKEN`); routes, auth, `Last-Event-ID` resume, and heartbeat are in [HTTP and SSE read-only API](/docs/http-api/).
- The daemon is spawned by the first client and inherits its environment; `Run` requests carry the client environment for config resolution, but the context fingerprint of the pre-assembled system prompt, control subcommands (`list` / `show` / `steer` / `queue` / `stop`), and tool subprocesses still use the daemon process's cwd and environment (known limitation).
- The CLI has no in-process execution mode; every prompt run executes through the daemon.
- Disconnect = abort for an in-progress `Run` connection: when the client drops the `Run` connection (including a Ctrl-C that loses the connection), the daemon marks the session stopped, kills every job it owns (including notify=false and descendant jobs), discards pending results, and starts **no** detached wake turn. Control-connection disconnects (such as `list/show/steer/queue/stop`) are unaffected. A new `Run` clears the stopped mark.
- Restart drops jobs: the job registry is memory-only and not persisted; after a daemon restart every live job is gone and its leftover process groups are not managed by the daemon (a normal `serve stop` synchronously kills all live bash process groups and peer child processes).

## Session subcommands

- `oir session list`: one line per session (capped at 1,000 rows): id, state (`running` or `idle`), created/updated timestamps, and title (or cwd when untitled).
- `oir session show <ID>`: key/value block with id, title, cwd, created/updated, events count, state, last stop_reason, model, usage totals (`cache_read` and `cache_write` are always `0` because persisted events omit cache tokens), cost (when available, excluding cache tokens), and stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Extra trailing positional args are ignored.
- `oir session steer <ID> <TEXT...>`: injects a user message into a running turn at the next step boundary (after the current tool batch, before the next model call; multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin). With no live runner (idle) it errors, pointing at `oir -s <ID> -p "…"` to resume (same for queue). A child session (a subagent/peer job session) refuses steer/queue while idle, pointing at `agent_prompt`/`peer_prompt` continuation; a running child session accepts steer but `queue` errors (child sessions have no follow-up loop, so queued text would never be delivered).
- `oir session queue <ID> <TEXT...>`: delivers the message after the current turn ends (multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin); with no live runner (idle) it errors, pointing at `oir -s <ID> -p "…"` to resume. Child-session queue refusal follows the steer rule above.
- `oir session stop <ID>`: cancels the running turn and clears pending `steer`/`queue` (exits 0 itself, or 1 if idle; the cancelled Run process ends with `stop_reason: cancelled` and exit 130); with only live jobs (no live run) it still succeeds and kills those jobs; the cascade recursively kills the jobs the session owns and discards pending results. Stopping a child session does not mark the parent stopped: the parent receives one cancelled report and wakes normally. A peer job has no daemon session lease, so `session stop <peer_job_id>` reports not running — use `peer_kill` / `job_kill` to terminate a peer. The session stays resumable. Extra trailing positional args are ignored.

`session list` / `show` / `steer` / `queue` / `stop` also honor `--output-format json|stream-json`, emitting `sessions` / `session` / `ack` JSON lines.

## Peer subcommands

- `oir peers`: list every effective peer template, one per line with `|`-separated fields (`name | kind | [cmd: … | ]desc: … | [model: … | ][effort: …]`; model / effort segments are left out when the template omits them), plus an error row (`<name> ERROR <message>`) for each template file that failed to parse; prints `(no peers configured)` only when both templates and error rows are empty; template parse errors do not change the exit code (still 0; only failing to load the config itself exits 2). See [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/).

## Flags

| Flag                           | Notes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-p, --print`                  | One-shot mode (print mode): run a single turn, print it per `--output-format`, then exit; requires a prompt (or `--prompt-file`) and exits 2 without one.                                                                                                                                                                                                                                                                                                                                                                         |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`; non-text formats work only with `-p` and exit 2 without it.                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, rejects empty, whitespace-only, and invalid UTF-8 inputs, and strips trailing line breaks.                                                                                                                                                                                                                                                                                                                                                                        |
| `-m, --model <MODEL>`          | Selects a model from the configured models (takes precedence over the config `model`; an unknown id errors and lists the configured ids).                                                                                                                                                                                                                                                                                                                                                                                         |
| `-c, --continue`               | Continue the most recent session for the current directory (creating one when there is none). Conflicts with `--session`.                                                                                                                                                                                                                                                                                                                                                                                                         |
| `-s, --session [<ID>]`         | Use this session: with an ID, resume it if it exists or create it with this id; without an ID, start a new session. Conflicts with `--continue`.                                                                                                                                                                                                                                                                                                                                                                                  |
| `--work-dir <PATH>`            | Working directory for this run (session cwd and prompt/tool cwd); missing or non-directory paths error with exit 2; prompt runs only.                                                                                                                                                                                                                                                                                                                                                                                             |
| `--profile <PROFILE>`          | Selects the config-root profile (`~/.oir/profile/<profile>`; a preset name's `oir-` prefix is stripped, e.g. `oir-relay` → `relay`; `default` when omitted, or set `$OIR_PROFILE`); applies to prompt runs (new session / `-p`) and to `init` / `serve` / `ui` / `peers` / `session list` — combining it with `-c` / `--continue` or `session steer/queue/stop/show` is a conflict (exit 2), because those locate the config root and daemon from the profile recorded on the session row (there is no profile download command). |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `--fast`                       | Fast mode.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `-h, --help` / `-v, --version` | Prints help / version (`oir 0.0.16`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

Removed flags (passing any exits 2 with an argument error): `-g` / `--global`, `--new`, `--interactive` / `-i` (omitting `-p` enters interactive mode by default and every run starts a new session; use `-c`/`--continue` to resume the latest or `-s`/`--session <ID>` to name one); `--file`, `--no-save` (prompts are positional; use `--prompt-file` for files); `--db`, `--image`; and the permission flags `--read-only` / `-y` / `--yes` / `--yolo` (tool calls have no permission gate).

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `model_name`, `stop_reason`, `is_error`, `error`, `result`, `report_path`, `steps`, `stats`, `usage` (`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`), and `cost` (`input` / `output` / `cacheRead` / `cacheWrite` / `total`). `stats` is derived from this turn's events: `tool_calls` / `tool_errors` (outer tool_use / tool_result errors), `inner_tool_calls` / `inner_tool_errors` (codemode script `tools.*` calls and errors), `poll_calls` (`job_list` and `job_status` query calls, counting outer and codemode inner calls together), `retries` (model request retries), `steps`, and `stop_reasons` (assistant stop_reason counts per step).
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end; warnings and config errors still go to stderr, while runtime errors print to stderr only in `text` mode.

## Exit codes

| Exit code | Meaning                                                                                                                                                                                                                                    |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 0         | Success (including `--help` / `--version`).                                                                                                                                                                                                |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first; pre-turn failures like `no model configured` exit 1 with empty stdout and stderr), unknown session, nothing running.                  |
| 2         | Config / argument error: argument parse failure, conflicting flags, config load failure, `-p` without a prompt, or a first run with no providers/models configured at all (prints setup guidance and exits 2 without entering the daemon). |
| 130       | The turn was cancelled by `oir session stop`.                                                                                                                                                                                              |

With `-p` and no prompt (and no `--prompt-file`), oir prints `oir: --print requires a prompt` and exits 2; without `-p` and without a prompt, it enters the interactive loop directly.

## Interactive mode

Without `-p`, oir loops in the terminal by default: print a `› ` prompt, read input, run one turn on the same session, stream the assistant text, wait for the next input. `exit` or EOF (Ctrl-D) quits with exit code 0.

- **Input (TTY)**: Enter submits, Ctrl+J or Shift+Enter inserts a newline (multiline input); Alt+←/→ and Ctrl+←/→ jump by word, ←/→ move, Home/End (or Ctrl-A/E), Ctrl-U/K/W delete, Backspace/Delete, ↑/↓ walks this session's history; pasted text keeps its newlines. Ctrl-C: with text in the buffer it clears the input; on an empty prompt the first press shows a "press again to exit" hint and the second exits 0; during a running turn it cancels the turn (ends as `cancelled`, back to the prompt, same session). Non-TTY (piped) input keeps plain line-by-line reading.
- **Rendering (ANSI when stdout is a TTY and `NO_COLOR` is unset, otherwise plain text)**:
  - The submitted user message: a full-width dark-blue background block (one cell of padding on each side, wrapped to the terminal width).
  - Assistant text: lightweight line-by-line markdown (headings, `**bold**`, `*italic*`, inline code, fenced code blocks, lists, quotes, `[text](url)` → `text (url)`), still streaming per line; GFM pipe tables render as rounded-border tables (bold header, column alignment).
  - Tool calls: one full-width grey background block per call, `✓ <tool> <args>` (failure `✗`, green/red, tool name bold), with the main argument extracted per tool (read: path + line window; write/edit: path; bash: command collapsed to one line; job_list: no extra text; job_status/job_kill: job_id; agent_prompt: task; agent_steer/agent_kill: task / job_id; other and MCP tools: compact JSON); wrapped to the terminal width (`COLUMNS`, falling back to 80 when unset or invalid), nothing is truncated. Each inner `tools.*` call inside a codemode script also prints its own ✓/✗ line; the outer codemode shows only `✓ codemode` (not the whole script); a failed outer tool adds a `✗ <tool>: <first error line>` line after the block.

A prompt (or `--prompt-file`) runs first and then the loop starts; `-c`/`--continue`, `--session [<id>]`, `--work-dir`, `--model`, `--effort`, and `--fast` work as usual (the session resolved by the first turn is reused for the whole loop). Non-text output formats require `-p` (`json` / `stream-json` without `-p` exit 2); `-p`, `-c`, `--session`, and `--work-dir` cannot be combined with subcommands.

For config keys overridden by flags see the [Configuration guide](/docs/configuration/).
