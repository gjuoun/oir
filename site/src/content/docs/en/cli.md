---

title: CLI reference
description: All flags, subcommands, output formats and exit codes.
order: 10
section: config
---

# CLI reference

`oir` parses CLI arguments, loads config and sends every prompt run to a local daemon; `oir session ...` manages and controls sessions, `oir serve` controls the daemon, and `-i/--interactive` starts interactive mode.

## Usage

```
oir [OPTIONS] [PROMPT]
oir -i [PROMPT]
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
- `oir setup`: repeatable; in a terminal, interactively appends a provider (API type, provider name — an existing name prompts you to rename it or type `overwrite` — `base_url`, API key or env var name), then fetches that provider's model list and requires selecting at least one model (indices such as `1,3,5`; on a failed or empty fetch it falls back to comma-separated model ids), merging the provider and chosen models back into `config.json` (0600, for humans) while keeping other providers, models and keys; without a terminal it only prints guidance and exits 2.

A default prompt run uses **directory mode**: one session per directory (auto-created on first use, reused on later runs in that directory). `-g` / `--global` uses one shared global session across directories; `--new` starts a fresh session (a new session for this directory, or resets the global session with `-g`); `--session <id>` uses that session (resume if it exists, create it with that id if not); `--work-dir <path>` sets the working directory for this run (session cwd and prompt/tool cwd).

## Daemon mode

Every prompt run goes through a local daemon, isolated per config directory (each config directory has its own daemon) and reached over a local Unix domain socket (a named pipe on Windows; same protocol). See [Config location and schema](/docs/config-location/) for config directory resolution and the daemon's socket/pid/log file locations. `--version` and `--help` are still handled locally (hand-written parser; exit codes: help/version 0, usage errors 2).

- The first call auto-spawns the daemon; later calls reuse the same process. Concurrent first calls serialize startup on `daemon.lock` in the config directory, so only one daemon binds the socket and the rest reuse the ready daemon. When the daemon is absent, a previous run left a stale socket, or a `Run` request detects a binary upgrade version mismatch, the client cleans up and restarts it (only `Request::Run` carries `version` and retries once automatically; control subcommands and `serve` skip version checks).
- The daemon stays resident until explicitly stopped; there is no idle auto-exit. Use `oir serve <start|stop|restart|status>` to control or inspect it: `start` spawns the daemon (or reports the running one) and prints pid/socket once ready; `stop` makes the daemon flush every store, exit, and waits for the socket and pid file to disappear; `restart` stops then starts; `status` prints running state, pid, socket path and the CLI binary's compiled-in version (not queried from the running daemon). `serve` loads no config and locates the daemon by config directory only (see [Config location and schema](/docs/config-location/)).
- The daemon is spawned by the first client and inherits its environment; `Run` requests carry the client environment for config resolution, but `bundle()`'s context fingerprint, control subcommands (`list` / `show` / `steer` / `queue` / `stop`, including turns spawned by `steer` / `queue` on idle sessions), and tool subprocesses still use the daemon process's cwd and environment (known limitation).
- The CLI has no in-process execution mode; every prompt run executes through the daemon.

## Session subcommands

- `oir session list`: one line per session (capped at 1,000 rows): id, state (`running` or `idle`), created/updated timestamps, and title (or cwd when untitled).
- `oir session show <ID>`: key/value block with id, title, cwd, created/updated, events count, state, last stop_reason, model, usage totals (`cache_read` and `cache_write` are always `0` because persisted events omit cache tokens), cost (when available, excluding cache tokens) and stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons). Extra trailing positional args are ignored.
- `oir session steer <ID> <TEXT...>`: injects a user message into a running turn at the next step boundary (after the current tool batch, before the next model call; multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin). On an idle session it behaves like `queue`.
- `oir session queue <ID> <TEXT...>`: delivers the message after the current turn ends (multiple `<TEXT...>` tokens are joined with spaces, `-` reads stdin); the daemon starts a new turn with it.
- `oir session stop <ID>`: cancels the running turn and clears pending `steer`/`queue` (exits 0 itself, or 1 if idle; the cancelled Run process ends with `stop_reason: cancelled` and exit 130); the session stays resumable. Extra trailing positional args are ignored.

`session list` / `show` / `steer` / `queue` / `stop` also honor `--output-format json|stream-json`, emitting `sessions` / `session` / `ack` JSON lines.

## Flags

| Flag                           | Notes                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-m, --model <MODEL>`          | Selects a model from the configured models (takes precedence over the config `model`; an unknown id errors and lists the configured ids).                                                                                                                                                                                                                              |
| `-g, --global`                 | Global mode: one shared global session across all directories; when the cwd differs from the previous turn, appends a `cwd changed: <old> → <new>` user message (global mode only).                                                                                                                                                                                    |
| `--new`                        | Fresh session: a new session for this directory, or resets the global session with `-g`. Conflicts with `--session`.                                                                                                                                                                                                                                                   |
| `-s, --session <ID>`           | Use this session: resume it if it exists, create it with this id if not. Conflicts with `--global` / `--new`.                                                                                                                                                                                                                                                          |
| `--work-dir <PATH>`            | Working directory for this run (session cwd and prompt/tool cwd); missing or non-directory paths error with exit 2; prompt runs only.                                                                                                                                                                                                                                  |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, rejects empty, whitespace-only and invalid UTF-8 inputs, and strips trailing line breaks.                                                                                                                                                                                                              |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`.                                                                                                                                                                                                                                                                                                                             |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                                                                                                                                                                                                                                                         |
| `--fast`                       | Fast mode.                                                                                                                                                                                                                                                                                                                                                             |
| `-i, --interactive`            | Interactive mode: prompt `› `, read a line, run one turn on the same session and stream the reply; each tool call prints `✓ <tool> {params}` on stdout truncated to the terminal width (`COLUMNS`, default 80, trailing `…`, no wrapping); `exit` / EOF (Ctrl-D) exits 0; a prompt given with `-i` runs first, then the loop; text output only (other formats exit 2). |
| `-h, --help` / `-v, --version` | Prints help / version (`oir 0.0.2`).                                                                                                                                                                                                                                                                                                                                   |

`-p/--print`, `-c/--continue`, `--file` and `--no-save` are removed (OIR-125): the prompt is positional and a specific session is picked with `--session <ID>`. `--db` is removed (OIR-30), `--image` is removed (OIR-68), and the permission flags `--read-only` / `-y` / `--yes` / `--yolo` are removed (OIR-90; tool calls no longer pass a gate): passing any removed flag exits with an argument error (exit 2).

## Interactive mode

`-i` / `--interactive` loops in the terminal: print a `› ` prompt, read one line, run one turn on the same session, stream the assistant text, wait for the next line. `exit` or EOF (Ctrl-D) quits with exit code 0. Every tool call prints one line on stdout, `✓ <tool> {params}` (for example `✓ read {"path":"src/main.rs"}`), truncated to the terminal width: width comes from the `COLUMNS` environment variable, falling back to 80 when unset or invalid, cut with a trailing `…` and never wrapped.

A prompt (or `--prompt-file`) given with `-i` runs first and then the loop starts; `-g`/`--global`, `--new`, `--session <id>`, `--work-dir`, `--model`, `--effort` and `--fast` work as usual (the session resolved by the first turn is reused for the whole loop). `-i` supports only `--output-format text` (json / stream-json error with exit 2) and cannot be combined with subcommands.

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `model_name`, `stop_reason`, `is_error`, `error`, `result`, `report_path`, `steps`, `stats`, `usage` (`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`) and `cost` (`input` / `output` / `cacheRead` / `cacheWrite` / `total`). `stats` is derived from this turn's events: `tool_calls` / `tool_errors` (outer tool_use / tool_result errors), `inner_tool_calls` / `inner_tool_errors` (codemode script `tools.*` calls and errors), `poll_calls` (`process` `status`/`list`), `retries` (model request retries), `steps` and `stop_reasons` (assistant stop_reason counts per step).
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end; warnings and config errors still go to stderr, while runtime errors print to stderr only in `text` mode.

## Exit codes

| Exit code | Meaning                                                                                                                                                                                                                   |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0         | Success (including `--help` / `--version`).                                                                                                                                                                               |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first; pre-turn failures like `no model configured` exit 1 with empty stdout and stderr), unknown session, nothing running. |
| 2         | Config / argument error: argument parse failure, conflicting flags, config load failure, no prompt without `-i`.                                                                                                          |
| 130       | The turn was cancelled by `oir session stop`.                                                                                                                                                                             |

Without a prompt and without `-i` it prints `oir: no prompt (use -i for interactive mode)` and exits with code 2.

For config keys overridden by flags see [Configuration guide](/docs/configuration/).
