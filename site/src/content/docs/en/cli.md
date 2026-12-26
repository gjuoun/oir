---

title: CLI reference
description: All flags, output formats, exit codes and interactive mode status.
order: 13
section: config
---

# CLI reference

`oir` parses CLI arguments, loads config and sends every headless command to a local daemon to run a single Turn; the `oir serve` subcommand controls the daemon; interactive mode is not wired up yet.

## Daemon mode

Every `oir -p` / `--prompt-file` command runs through a local daemon, isolated per config directory (each config directory has its own daemon) and reached over a local Unix domain socket. See [Config location and schema](/docs/config-location/) for config directory resolution and the daemon's socket/pid/log file locations. `--version` and `--help` are still handled locally (hand-written parser; exit codes: help/version 0, usage errors 2).

- The first call auto-spawns the daemon; later calls reuse the same process. When the daemon is absent, a previous run left a stale socket, or a binary upgrade causes a version mismatch, the client cleans up and restarts it (a version mismatch is retried once automatically).
- The daemon stays resident until explicitly stopped; there is no idle auto-exit. Use `oir serve <start|stop|restart|status>` to control or inspect it: `start` spawns the daemon (or reports the running one) and prints pid/socket once ready; `stop` makes the daemon flush every store, exit, and waits for the socket and pid file to disappear; `restart` stops then starts; `status` prints running state, pid, socket path and version. `serve` loads no config and locates the daemon by config directory only (see [Config location and schema](/docs/config-location/)).
- The daemon is spawned by the first client and inherits its environment; requests carry the client environment for config resolution, but tool and hook subprocesses still inherit the daemon process environment (known limitation).
- Output formats, stderr shape and exit codes are identical to in-process execution.

## Flags

| Flag                           | Notes                                                                                                                                                                                 |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-p, --print <PROMPT>`         | Headless run of one Turn, printing the result.                                                                                                                                        |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, an empty file errors; mutually exclusive with `-p`, accepts no positional arguments, and strips trailing line breaks. |
| `-m, --model <ID>`             | Selects a model from the configured models (takes precedence over the config `model`; an unknown id errors and lists the configured ids).                                             |
| `-s, --session <ID>`           | Resumes the given session (full id or prefix); a missing id errors with `no session <id>`.                                                                                            |
| `-c, --continue`               | Continues the latest session for the current directory, or creates one if none exists.                                                                                                |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`.                                                                                                                                            |
| `--file <FILE>`                | Repeatable; inline text attachment (1 MiB per file, rejects binaries containing NUL), requires `-p` or `--prompt-file`.                                                               |
| `--no-save`                    | Uses the in-memory event store `:memory:`; cannot be combined with `-c` or `-s`.                                                                                                      |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                                                                        |
| `--fast`                       | Fast mode.                                                                                                                                                                            |
| `-h, --help` / `-v, --version` | Prints help / version (`oir 0.0.1`).                                                                                                                                                  |

`--db` is removed (OIR-30), `--image` is removed (OIR-68), and the permission flags `--read-only` / `-y` / `--yolo` are removed (OIR-90; tool calls no longer pass a gate): passing either exits with an argument error (exit 2); unimplemented flags such as `--no-net`, `--write-root` and `--plugin` do not exist either, and report `unexpected argument` with exit 2. Images are no longer attached via the CLI: have the model read the image file with the `media_read` tool (sent to the model as an image block, see [Built-in tools](/docs/tools/)).

Each `--file` attachment is prepended to the prompt as an `<attached file path="...">...</attached>` block, with multiple blocks joined by newlines; nothing is expanded (commands/skills were removed in OIR-90).

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `model_name`, `stop_reason`, `is_error`, `error`, `result`, `report_path`, `steps`, `usage` (`input_tokens` / `output_tokens` / `cache_read_tokens` / `cache_write_tokens`) and `cost` (`input` / `output` / `cacheRead` / `cacheWrite` / `total`).
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end; warnings and errors still go to stderr.

## Exit codes

| Exit code | Meaning                                                                                                                            |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| 0         | Success (including `--help` / `--version`).                                                                                        |
| 2         | Config / argument error: argument parse failure, conflicting flags, config load failure, entering interactive mode with no prompt. |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first).                              |

Interactive mode is not wired up yet: without `-p` or `--prompt-file` it prints `oir: interactive mode not wired yet (use -p <prompt>)` and exits with code 2.

For config keys overridden by flags see [Configuration guide](/docs/configuration/).
