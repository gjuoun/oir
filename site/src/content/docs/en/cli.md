---

title: CLI reference
description: All flags, subcommands, output formats and exit codes.
order: 10
section: config
---

# CLI reference

`oir` parses CLI arguments, loads config and sends every prompt run to a local daemon; `oir session ...` manages and controls sessions, and `oir serve` controls the daemon. Interactive mode is not wired up yet.

## Usage

```
oir [OPTIONS] [PROMPT]
oir session new [PROMPT]
oir session continue [<ID>] [PROMPT]
oir session list
oir session show <ID>
oir session steer <ID> <TEXT...>
oir session queue <ID> <TEXT...>
oir session stop <ID>
oir serve <start|stop|restart|status>
oir init
oir setup
```

PROMPT is positional (multiple positional tokens are joined with spaces); `-` reads stdin.

- `oir init`: non-interactively writes a template config with placeholder values to `config.json` in the config directory and prints its path (for agents and scripts); fill in the API key and model per [Configuration](/docs/configuration/) afterwards. With a provider/model already configured it changes nothing and reports the existing config.
- `oir setup`: in a terminal, interactively guides you through configuring the first provider (API type, `base_url`, API key or env var name, model id) and writes `config.json` (0600, for humans); without a terminal it only prints guidance and exits 2, and it never overwrites existing configuration.

## Daemon mode

Every prompt run goes through a local daemon, isolated per config directory (each config directory has its own daemon) and reached over a local Unix domain socket (a named pipe on Windows; same protocol). See [Config location and schema](/docs/config-location/) for config directory resolution and the daemon's socket/pid/log file locations. `--version` and `--help` are still handled locally (hand-written parser; exit codes: help/version 0, usage errors 2).

- The first call auto-spawns the daemon; later calls reuse the same process. Concurrent first calls serialize startup on `daemon.lock` in the config directory, so only one daemon binds the socket and the rest reuse the ready daemon. When the daemon is absent, a previous run left a stale socket, or a `Run` request detects a binary upgrade version mismatch, the client cleans up and restarts it (only `Request::Run` carries `version` and retries once automatically; control subcommands and `serve` skip version checks).
- The daemon stays resident until explicitly stopped; there is no idle auto-exit. Use `oir serve <start|stop|restart|status>` to control or inspect it: `start` spawns the daemon (or reports the running one) and prints pid/socket once ready; `stop` makes the daemon flush every store, exit, and waits for the socket and pid file to disappear; `restart` stops then starts; `status` prints running state, pid, socket path and the CLI binary's compiled-in version (not queried from the running daemon). `serve` loads no config and locates the daemon by config directory only (see [Config location and schema](/docs/config-location/)).
- The daemon is spawned by the first client and inherits its environment; `Run` requests carry the client environment for config resolution, but `bundle()`'s context fingerprint, control subcommands (`list` / `show` / `steer` / `queue` / `stop`, including turns spawned by `steer` / `queue` on idle sessions), and tool subprocesses still use the daemon process's cwd and environment (known limitation).
- The CLI has no in-process execution mode; every prompt run executes through the daemon.

## Session subcommands

- `oir session new [PROMPT]`: creates a new session. With PROMPT it runs the first turn; without PROMPT it only creates the session and prints its plain-text id (ignoring `--output-format`).
- `oir session continue [<ID>] [PROMPT]`: resumes the given session (positional `<ID>` overrides `-s`; a single positional arg matching no session or `-` is treated as the prompt), or the most recent session in the current directory when omitted (creating a new one if none exists); without PROMPT it prints the plain-text id (ignoring `--output-format`).
- `oir session list`: one line per session (capped at 1,000 rows): id, state (`running` or `idle`), created/updated timestamps, and title (or cwd when untitled).
- `oir session show <ID>`: key/value block with id, title, cwd, created/updated, events count, state, last stop_reason, model, usage totals (`cache_read` and `cache_write` are always `0` because persisted events omit cache tokens), cost (when available, excluding cache tokens) and stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Extra trailing positional args are ignored.
- `oir session steer <ID> <TEXT...>`: injects a user message into a running turn at the next step boundary (after the current tool batch, before the next model call; multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin). On an idle session it behaves like `queue`.
- `oir session queue <ID> <TEXT...>`: delivers the message after the current turn ends (multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin); the daemon starts a new turn with it.
- `oir session stop <ID>`: cancels the running turn and clears pending `steer`/`queue` (exits 0 itself, or 1 if idle; the cancelled Run process ends with `stop_reason: cancelled` and exit 130); the session stays resumable. Extra trailing positional args are ignored.

`session list` / `show` / `steer` / `queue` / `stop` also honor `--output-format json|stream-json`, emitting `sessions` / `session` / `ack` JSON lines.

## Flags

| Flag                           | Notes                                                                                                                                                                                              |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-m, --model <MODEL>`          | Selects a model from the configured models (takes precedence over the config `model`; an unknown id errors and lists the configured ids).                                                          |
| `-s, --session <ID>`           | For `oir` / `oir session new`, uses the given id for a new session (errors if it exists); for `oir session continue` without positional `<ID>`, resumes that existing session (errors if missing). |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, rejects empty, whitespace-only and invalid UTF-8 inputs, and strips trailing line breaks.                                          |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`.                                                                                                                                                         |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                                                                                     |
| `--fast`                       | Fast mode.                                                                                                                                                                                         |
| `-h, --help` / `-v, --version` | Prints help / version (`oir 0.0.2`).                                                                                                                                                               |

`-p/--print`, `-c/--continue`, `--file` and `--no-save` are removed (OIR-125): the prompt is positional and session continuation is `oir session continue`. `--db` is removed (OIR-30), `--image` is removed (OIR-68), and the permission flags `--read-only` / `-y` / `--yes` / `--yolo` are removed (OIR-90; tool calls no longer pass a gate): passing any removed flag exits with an argument error (exit 2).

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `model_name`, `stop_reason`, `is_error`, `error`, `result`, `report_path`, `steps`, `stats`, `usage` (`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`) and `cost` (`input` / `output` / `cacheRead` / `cacheWrite` / `total`). `stats` is derived from this turn's events: `tool_calls` / `tool_errors` (outer tool_use / tool_result errors), `inner_tool_calls` / `inner_tool_errors` (codemode script `tools.*` calls and errors), `poll_calls` (`process` `status`/`list`), `retries` (model request retries), `steps` and `stop_reasons` (assistant stop_reason counts per step).
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end; warnings and config errors still go to stderr, while runtime errors print to stderr only in `text` mode.

## Exit codes

| Exit code | Meaning                                                                                                                                                                                                                   |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0         | Success (including `--help` / `--version`).                                                                                                                                                                               |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first; pre-turn failures like `no model configured` exit 1 with empty stdout and stderr), unknown session, nothing running. |
| 2         | Config / argument error: argument parse failure, conflicting flags, config load failure, entering interactive mode with no prompt.                                                                                        |
| 130       | The turn was cancelled by `oir session stop`.                                                                                                                                                                             |

Interactive mode is not wired up yet: without a prompt (or `session new` / `session continue`) it prints `oir: interactive mode not wired yet (use a prompt or \`oir session new\`)` and exits with code 2.

For config keys overridden by flags see [Configuration guide](/docs/configuration/).
