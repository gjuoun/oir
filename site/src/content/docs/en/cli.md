---

title: CLI reference
description: All flags, subcommands, output formats and exit codes.
order: 13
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
```

PROMPT is positional; `-` reads stdin.

## Daemon mode

Every prompt run goes through a local daemon, isolated per config directory (each config directory has its own daemon) and reached over a local Unix domain socket (a named pipe on Windows; same protocol). See [Config location and schema](/docs/config-location/) for config directory resolution and the daemon's socket/pid/log file locations. `--version` and `--help` are still handled locally (hand-written parser; exit codes: help/version 0, usage errors 2).

- The first call auto-spawns the daemon; later calls reuse the same process. Concurrent first calls serialize startup on `daemon.lock` in the config directory, so only one daemon binds the socket and the rest reuse the ready daemon. When the daemon is absent, a previous run left a stale socket, or a binary upgrade causes a version mismatch, the client cleans up and restarts it (a version mismatch is retried once automatically).
- The daemon stays resident until explicitly stopped; there is no idle auto-exit. Use `oir serve <start|stop|restart|status>` to control or inspect it: `start` spawns the daemon (or reports the running one) and prints pid/socket once ready; `stop` makes the daemon flush every store, exit, and waits for the socket and pid file to disappear; `restart` stops then starts; `status` prints running state, pid, socket path and version. `serve` loads no config and locates the daemon by config directory only (see [Config location and schema](/docs/config-location/)).
- The daemon is spawned by the first client and inherits its environment; requests carry the client environment for config resolution, but tool and hook subprocesses still inherit the daemon process environment (known limitation).
- Output formats, stderr shape and exit codes are identical to in-process execution.

## Session subcommands

- `oir session new [PROMPT]`: creates a new session. With PROMPT it runs the first turn; without PROMPT it only creates the session and prints its id.
- `oir session continue [<ID>] [PROMPT]`: resumes the given session, or the most recent session in the current directory when the id is omitted. Without PROMPT it prints the resolved id.
- `oir session list`: one line per session: id, state (`running` or `idle`), created/updated timestamps, and title (or cwd when untitled).
- `oir session show <ID>`: key/value block with id, title, cwd, created/updated, events count, state, last stop_reason, model, usage totals, cost (when available) and stats (tool_calls/tool_errors, inner_tool_calls/inner_tool_errors, poll_calls, retries, steps, stop_reasons).
- `oir session steer <ID> <TEXT...>`: injects a user message into a running turn at the next step boundary (after the current tool batch, before the next model call). On an idle session it behaves like `queue`.
- `oir session queue <ID> <TEXT...>`: delivers the message after the current turn ends; the daemon starts a new turn with it.
- `oir session stop <ID>`: cancels the running turn (`stop_reason: cancelled`); the session stays resumable.

## Flags

| Flag                           | Notes                                                                                                                                     |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `-m, --model <MODEL>`          | Selects a model from the configured models (takes precedence over the config `model`; an unknown id errors and lists the configured ids). |
| `-s, --session <ID>`           | Uses the given id for a new session (an existing id errors).                                                                              |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, an empty file errors, and trailing line breaks are stripped.              |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`.                                                                                                |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                            |
| `--fast`                       | Fast mode.                                                                                                                                |
| `-h, --help` / `-v, --version` | Prints help / version (`oir 0.0.1`).                                                                                                      |

`-p/--print`, `-c/--continue`, `--file` and `--no-save` are removed (OIR-125): the prompt is positional and session continuation is `oir session continue`. `--db` is removed (OIR-30), `--image` is removed (OIR-68), and the permission flags `--read-only` / `-y` / `--yolo` are removed (OIR-90; tool calls no longer pass a gate): passing any removed flag exits with an argument error (exit 2).

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `model_name`, `stop_reason`, `is_error`, `error`, `result`, `report_path`, `steps`, `stats`, `usage` (`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`) and `cost` (`input` / `output` / `cacheRead` / `cacheWrite` / `total`). `stats` is derived from this turn's events: `tool_calls` / `tool_errors` (outer tool_use / tool_result errors), `inner_tool_calls` / `inner_tool_errors` (codemode script `tools.*` calls and errors), `poll_calls` (`process` `status`/`list`), `retries` (model request retries), `steps` and `stop_reasons` (assistant stop_reason counts per step).
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end; warnings and errors still go to stderr.

## Exit codes

| Exit code | Meaning                                                                                                                                 |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| 0         | Success (including `--help` / `--version`).                                                                                             |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first), unknown session, nothing running. |
| 2         | Config / argument error: argument parse failure, conflicting flags, config load failure, entering interactive mode with no prompt.      |
| 130       | The turn was cancelled by `oir session stop`.                                                                                           |

Interactive mode is not wired up yet: without a prompt (or `session new` / `session continue`) it prints `oir: interactive mode not wired yet` and exits with code 2.

For config keys overridden by flags see [Configuration guide](/docs/configuration/).
