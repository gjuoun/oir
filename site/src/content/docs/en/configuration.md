---

title: Configuration guide
description: The config directory, the single config.json file, merge precedence, main config keys and --no-save constraints.
order: 11
section: config
---

# Configuration guide

oir loads and merges a single `config.json` by layer, with providers, models and MCP servers all declared in that one file; for CLI flags see [CLI reference](/docs/cli/).

## Config directory

Config directory resolution order: `$OIR_CONFIG_DIR` (when non-empty; errors if set but the directory does not exist) → `$XDG_CONFIG_HOME/oir` → `$HOME/.config/oir`. The user `config.json` and the event store `oir.db` are both relative to that directory; when all three variables are unavailable the database falls back to the relative path `oir/oir.db`.

`config.json` holds credentials (`api_key`), so keep it owner-only readable (`chmod 600` is recommended; the code does not enforce it). Old-location config is not migrated automatically — declare providers, models and MCP config afresh in the current `config.json` format.

## Single-file config

Each layer has exactly one config file:

| #   | File                       | Notes                                                                                                                               |
| --- | -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| 1   | `<config dir>/config.json` | User-layer config (trusted); `providers`, `models` and the `mcp` key are declared here, and `permissions` rules load from here too. |
| 2   | `<cwd>/.oir/config.json`   | Project-layer config (untrusted), can override ordinary config keys; some trusted-only keys are ignored.                            |

The `mcp` key holds the MCP server list (top-level `servers` or `mcpServers`); see [MCP](/docs/mcp/).

## JSON Schema

The JSON Schema for `config.json` is hosted at <https://oir.qqntt.com/schema/config.schema.json>. Add `"$schema"` at the top level of `config.json` and editors autocomplete and validate the file as draft 2020-12:

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "group/flash"
}
```

The `$schema` key itself is ignored by oir and does not change runtime behavior; the schema only describes the JSON structure, so model/provider references and environment values are still checked at startup or request time.

## Merge precedence

From lowest to highest:

1. Defaults
2. User `config.json`
3. Project `.oir/config.json`
4. CLI flags

`providers` and `models` merge key by key: a project entry with the same name/id overrides the user one, and other entries are kept. The `mcp` key accumulates in user → project order, as do `hooks`. Model, base URL and permission mode have no environment-variable override; they come only from config and CLI flags (`-m` selects `model`, `--effort` / `--fast` override their config keys). `permissions` rules are trusted only at the user layer; bad rules in the project layer abort startup.

## Main `config.json` keys

| Key                                                          | Default / values                                                                                                                                                                                                                                                                |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `model`                                                      | Default model id, must be a configured `models` id; `-m` overrides the selection. With no `model` / `-m` and no configured models, loading errors and lists the configured ids.                                                                                                 |
| `providers`                                                  | Provider declarations: `api` (four values, see [Models and providers](/docs/models/)), `base_url`, and either `api_key` or `api_key_env`.                                                                                                                                       |
| `models`                                                     | Model declarations: required `provider` naming a defined provider; optional `name` / `reasoning` / `efforts` / `fast` / `fast_tier` / `contextWindow` / `maxTokens` / `input` / `cost` / `thinkingLevelMap` / `compat` capabilities, see [Models and providers](/docs/models/). |
| `mcp`                                                        | MCP server list (top-level `servers` or `mcpServers`), accumulated across layers; see [MCP](/docs/mcp/).                                                                                                                                                                        |
| `permission_mode` (alias `mode`)                             | `ask` (default) / `auto` / `yolo` / `read-only`.                                                                                                                                                                                                                                |
| `session` / `continue_last`                                  | Session id and continue-latest-session switch (corresponding to `-s` / `-c`).                                                                                                                                                                                                   |
| `max_steps` / `max_tokens`                                   | Per-Turn step cap 200; single-output cap, 0 falls back to the model's `maxTokens` (default 16,384).                                                                                                                                                                             |
| `bash_timeout_ms`                                            | Default bash timeout, default 120,000.                                                                                                                                                                                                                                          |
| `write_roots`                                                | Extra writable roots (the write root defaults to cwd).                                                                                                                                                                                                                          |
| `effort` / `fast` / `prompt_cache`                           | Reasoning effort (default `high`), fast mode (default `false`), prompt cache `5m` (default) / `1h` / `off`.                                                                                                                                                                     |
| `subagents` / `subagent_max_parallel` / `subagent_max_depth` | `on` (default) / `explicit` / `off`; parallel 20; depth 1.                                                                                                                                                                                                                      |
| `hooks` / `skills`                                           | Lifecycle hooks and skill discovery settings; see [Hooks](/docs/hooks/) and [commands and skills](/docs/prompts/).                                                                                                                                                              |
| `append_system_prompt` / `append_system_prompt_file`         | Text appended to the end of the **root session's** system prompt (after the preamble and skills); see below. Not passed to subagents.                                                                                                                                           |
| `permissions`                                                | `allow` / `ask` / `deny` rule list; see [Permissions](/docs/permissions/).                                                                                                                                                                                                      |

- `db`, `budget_usd`, `auto_mode` and `compact_threshold` are removed (`compact_threshold` per OIR-79: the trigger now derives from the model's `contextWindow` and `maxTokens`), and the top-level `base_url` key is retired too (base URL belongs to a provider): any of them in `config.json` is a config error naming the key.
- Unknown keys are ignored; type errors and invalid values (unknown `permission_mode`, unknown provider `api`, a model pointing at an undefined provider) are config errors naming the file and key.
- `--no-save` switches the event store to in-memory `:memory:` (nothing on disk) and cannot be combined with `-c/--continue` or `-s/--session`.

## Appending to the system prompt

A harness can append a fixed block of text to the end of the **root session's** system prompt (after the preamble and the skills section), verbatim, without rewriting the preamble itself. Pick one of two forms:

- `append_system_prompt`: an inline string.
- `append_system_prompt_file`: a file path; relative paths resolve against the directory holding `config.json` (the config dir), absolute paths are used as-is.

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "append_system_prompt_file": "persona.md"
}
```

Both keys in the same `config.json`, or an unreadable file, is a config error naming the key and the file; an empty string is the same as unset. Only the user layer may set them: an untrusted project config (`<cwd>/.oir/config.json`) setting either key is a config error.

The appended text goes to the **root session only**: subagents spawned through the `agent` tool still get the shared base system prompt (preamble + skills) without the append; see [Subagents](/docs/subagents/).

For command and skill directory search rules see [commands and skills](/docs/prompts/); for all CLI flags see [CLI reference](/docs/cli/).
