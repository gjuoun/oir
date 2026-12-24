---

title: CLI reference
description: All flags, output formats, exit codes and interactive mode status.
order: 13
section: config
---

# CLI reference

`oir` parses clap flags, loads config and runs a single headless Turn; there are no subcommands, and interactive mode is not wired up yet.

## Flags

Defined in `crates/oir/src/client/cli/args.rs`:

| Flag                           | Notes                                                                                                                                                                |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-p, --print <PROMPT>`         | Headless run of one Turn, printing the result.                                                                                                                       |
| `--prompt-file <PATH>`         | Read the prompt from a file: capped at 16 MiB, `-` reads stdin, an empty file errors; mutually exclusive with `-p` and positional arguments.                         |
| `-m, --model <ID>`             | Overrides the model (takes precedence over config and `OIR_MODEL`).                                                                                                  |
| `-s, --session <ID>`           | Resumes the given session; a missing id errors with `no session <id>`.                                                                                               |
| `-c, --continue`               | Continues the latest session for the current directory, or creates one if none exists.                                                                               |
| `--read-only`                  | Read-only permission mode: rejects writes, shell and MCP; mutually exclusive with `-y` / `--yolo`.                                                                   |
| `-y, --yes`                    | Auto permission mode; mutually exclusive with `--read-only` / `--yolo`.                                                                                              |
| `--yolo`                       | Yolo permission mode: skips approval, hard limits and deny rules still apply; mutually exclusive with `--read-only` / `-y`.                                          |
| `--output-format <FORMAT>`     | `text` (default) / `json` / `stream-json`.                                                                                                                           |
| `--image <FILE>`               | Repeatable; only validates the file is readable and non-empty, placed as the text placeholder `[image attached: <path>]` (image content blocks are not implemented). |
| `--file <FILE>`                | Repeatable; inline text attachment (1 MiB per file, rejects binaries containing NUL), requires `-p` or `--prompt-file`.                                              |
| `--no-save`                    | Uses the in-memory event store `:memory:`; cannot be combined with `-c` or `-s`.                                                                                     |
| `--effort <EFFORT>`            | Reasoning effort: `low` / `medium` / `high` / `xhigh` / `max`.                                                                                                       |
| `--fast`                       | Fast mode.                                                                                                                                                           |
| `-h, --help` / `-v, --version` | clap-generated help and version (`oir 0.0.1`).                                                                                                                       |

`--db` is removed (OIR-30): passing it exits with an argument error; unimplemented flags such as `--no-net`, `--write-root` and `--plugin` do not exist either, and clap reports an unexpected argument.

Each `--file` attachment is prepended to the prompt as an `<attached file path="...">...</attached>` block, with `--image` placeholders after them; attachment prefixes do not participate in command / skill expansion.

## Output formats

- `text` (default): streams model text, newline at the end; errors go to stderr (`oir: <msg>`).
- `json`: after the run finishes, prints one line of result JSON: `type`, `session_id`, `model`, `stop_reason`, `is_error`, `error`, `result`, `steps`, `usage`.
- `stream-json`: one line of JSON per Turn event (`text_delta` / `tool_call` / `tool_result` / `turn_end`), then one line of result JSON at the end (`crates/oir/src/client/cli/events.rs`).

## Exit codes

| Exit code | Meaning                                                                                                                        |
| --------- | ------------------------------------------------------------------------------------------------------------------------------ |
| 0         | Success (including `--help` / `--version` and `-p "/skills"`).                                                                 |
| 2         | Config / argument error: clap parse failure, conflicting flags, config load failure, entering interactive mode with no prompt. |
| 1         | Runtime error: Turn failure (non-text formats still print a result JSON with `is_error: true` first).                          |

Interactive mode is not wired up yet: without `-p` or `--prompt-file` it prints `oir: interactive mode not wired yet (use -p <prompt>)` and exits with code 2.

For config keys overridden by flags see [Configuration guide](/en/docs/configuration/), and for permission mode details see [Permissions](/en/docs/permissions/).
