---

title: Configuration guide
description: The config directory, 6 config files, merge precedence, environment variables, main config.json keys and --no-save constraints.
order: 11
section: config
---

# Configuration guide

oir loads and merges configuration by layer, and credentials have a separate fallback path; for CLI flags see [CLI reference](/en/docs/cli/).

## Config directory

Config directory resolution order: `$OIR_CONFIG_DIR` (when non-empty; errors if set but the directory does not exist) → `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir`. `config.json`, `projects.json`, `mcp.json` and the event store `oir.db` are all relative to that directory; when all three variables are unavailable the database falls back to the relative path `oir/oir.db`.

## The 6 config files

| #   | File                         | Notes                                                                                                                                                                               |
| --- | ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | `<config dir>/config.json`   | User-layer config (trusted); permission `permissions` rules are also loaded from here.                                                                                              |
| 2   | `<cwd>/.oir/config.json`     | Project-layer config (untrusted), can override ordinary config keys; some trusted-only keys are ignored.                                                                            |
| 3   | `<config dir>/projects.json` | Project config entries keyed by the cwd string (trusted layer).                                                                                                                     |
| 4   | `<config dir>/mcp.json`      | User MCP server config, see [MCP](/en/docs/mcp/).                                                                                                                                   |
| 5   | `<cwd>/.oir/mcp.json`        | Project MCP server config, appended after the user MCP config.                                                                                                                      |
| 6   | `secrets.json` fallback      | 0600 credentials file; path is `$OIR_CONFIG_DIR/secrets.json`, else `$XDG_DATA_HOME/oir/secrets.json`, else `$HOME/.local/share/oir/secrets.json`; macOS checks the keychain first. |

## Merge precedence

From lowest to highest:

1. Defaults
2. User `config.json`
3. Project `.oir/config.json`
4. The matching project entry from `projects.json`
5. Environment variables
6. CLI flags

Environment variables supported are `OIR_MODEL`, `OIR_BASE_URL`, `OIR_PERMISSION_MODE` (effective only when non-empty). `permissions` rules are trusted only at the user / projects layers; bad rules in the project layer abort startup.

## Main `config.json` keys

| Key                                                          | Default / values                                                                                                        |
| ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| `model` / `base_url`                                         | Model id and custom base URL; `OIR_MODEL` and `-m` can override.                                                        |
| `permission_mode` (alias `mode`)                             | `ask` (default) / `auto` / `yolo` / `read-only`; environment variable `OIR_PERMISSION_MODE`.                            |
| `session` / `continue_last`                                  | Session id and continue-latest-session switch (corresponding to `-s` / `-c`).                                           |
| `max_steps` / `max_tokens`                                   | Per-Turn step cap 200; single-output cap, 0 means fall back to 64,000.                                                  |
| `compact_threshold`                                          | Compaction threshold, default 400,000 tokens.                                                                           |
| `bash_timeout_ms`                                            | Default bash timeout, default 120,000.                                                                                  |
| `write_roots`                                                | Extra writable roots (the write root defaults to cwd).                                                                  |
| `effort` / `fast` / `prompt_cache`                           | Reasoning effort (default `high`), fast mode (default `false`), prompt cache `5m` (default) / `1h` / `off`.             |
| `providers`                                                  | Parsed, but consumers are not wired up yet.                                                                             |
| `subagents` / `subagent_max_parallel` / `subagent_max_depth` | `on` (default) / `explicit` / `off`; parallelism 6; depth 1.                                                            |
| `hooks` / `skills`                                           | Lifecycle hook and skill discovery settings, see [Hooks](/en/docs/hooks/) and [commands and skills](/en/docs/prompts/). |
| `permissions`                                                | `allow` / `ask` / `deny` rule lists, see [Permissions](/en/docs/permissions/).                                          |

- The three keys `db` (OIR-30), `budget_usd` and `auto_mode` (OIR-46) are removed: any of them appearing in `config.json` raises a config error naming that key directly.
- Unknown keys are ignored; type errors or invalid values (such as an unknown `permission_mode`) likewise raise a config error.
- `--no-save` switches the event store to in-memory `:memory:` (nothing written to disk) and cannot be combined with `-c/--continue` or `-s/--session`.

The directory search rules for commands and skills have moved to [commands and skills](/en/docs/prompts/); see [CLI reference](/en/docs/cli/) for the full flag table.
