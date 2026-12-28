---

title: Configuration guide
description: config.json merge precedence, main config keys and appending to the system prompt.
order: 10
section: config
---

# Configuration guide

oir loads and merges one `config.json` per layer, with providers, models and MCP servers all declared in that one file; see [Config location and schema](/docs/config-location/) for the config directory location, contents and JSON Schema, and the [CLI reference](/docs/cli/) for CLI flags.

## Merge precedence

From lowest to highest:

1. Defaults
2. User-layer `config.json` (trusted)
3. Project-layer `config.json` (untrusted)
4. CLI flags

- `providers` and `models` merge key by key: a project entry with the same name/id overrides the user one, and other entries are kept.
- The `mcp` key accumulates in user → project order.
- Model and base URL have no environment-variable override; they come only from config and CLI flags (`-m` selects `model`, `--effort` / `--fast` override their config keys; `--output-format` is CLI-only, not a `config.json` key). The project layer cannot set `append_system_prompt*` (see below); see [Config location and schema](/docs/config-location/) for both layer locations and the project layer file.

## Main `config.json` keys

The `model` key is the default model (a turn needs `model` or `-m`); the `effort` key is the default reasoning effort (`default: high`, overridden by `--effort`). Every default in this table is marked with a `default:` prefix.

| Key                                                          | Default / values                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `model`                                                      | Default model id (the `model` key is the default model), must be a configured `models` id; `-m` overrides the selection. With no `model` / `-m`, starting a session reports `no model configured` and lists the configured ids (also saying when no models are configured); an unknown model errors and lists the configured ids.                                                                                                                                                                                                                                                                                                                                                                            |
| `providers`                                                  | Provider declarations: required `api`, one of the four values (trimmed and lowercased while parsing, see [Models and providers](/docs/models/)), required non-empty `base_url`, and either `api_key` or `api_key_env`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `models`                                                     | Model declarations: required `provider`, which must name a defined provider after all layers merge; optional `name` / `reasoning` / `efforts` / `fast` / `fast_tier` / `contextWindow` / `maxTokens` / `input` / `cost` / `thinkingLevelMap` / `compat`, see [Models and providers](/docs/models/).                                                                                                                                                                                                                                                                                                                                                                                                          |
| `mcp`                                                        | MCP server list (top-level `servers` in the object, `mcpServers` also accepted; `servers` wins when both exist), accumulated across layers; see [MCP](/docs/mcp/).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `session` / `continue_last`                                  | Session id and continue-latest-session switch (the CLI starts a new session by default, `-c/--continue` continues the latest session for the cwd, `--session <id>` picks/creates a session); non-text `--output-format` requires `-p`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `max_tokens`                                                 | Single-output cap, where `default: 0` falls back to the model's `maxTokens` (`default: 16384` when the model sets none).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `effort` / `fast` / `prompt_cache`                           | `effort` is the default reasoning effort (non-empty string, `default: high`; `--effort` overrides it); `fast` takes a bool or `on` / `true` / `off` / `false` (`default: false`); `prompt_cache` takes `5m` (`default: 5m`) / `1h` / `off`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `subagents` / `subagent_max_parallel` / `subagent_max_depth` | `subagents` takes `on` (`default: on`) / `explicit` (case-sensitive), also accepting boolean `true`=`on`; `false` or `"off"` is a config error (`subagents cannot be disabled: the worker subagent is always available`); `explicit` adds no hard restriction, but appends a hint to `agent_prompt`'s description asking to use it only on explicit request; `subagent_max_parallel` `default: 20` (≥1); `subagent_max_depth` `default: 1` (because subagents are hardcoded non-spawning, only `0` vs `≥1` differs); the built-in `worker` template is always available — see [Config location and schema](/docs/config-location/) and [Subagents](/docs/subagents/) for template directories and overrides. |
| `peer_max_parallel`                                          | Cap on simultaneously running peer jobs, `default: 4` (≥1), independent of `subagent_max_parallel`; at the cap a new or continuing `peer_prompt` errors immediately instead of queueing; see [Peers](/docs/peers/) for peer templates and tools.                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `media_read`                                                 | Per-kind model override map: only the `image` kind is accepted (other kinds are config errors), and values must be non-empty model ids; `media_read` uses that model for one fresh model request and the model must exist in `models` (otherwise session start errors naming `media_read.image`); when unset it falls back to the session model, and a model whose `input` lacks image makes the tool error.                                                                                                                                                                                                                                                                                                 |
| `append_system_prompt` / `append_system_prompt_file`         | Text appended to the end of the **root session's** system prompt (after the preamble); see below. Not passed to subagents.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `experimental_layerfs`                                       | Experimental, `default: false`: adds a small `<layerfs>` section to the root session's system prompt; see [Experimental keys](#experimental-keys).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |

- `db`, `budget_usd`, `auto_mode`, `compact_threshold`, `bash_timeout_ms`, `max_steps`, top-level `base_url` and `permission_mode` / `mode` / `permissions` / `write_roots` / `skills` are removed; any of them in `config.json` is a config error naming the key (`compact_threshold` now derives from the model's `contextWindow` and effective output cap; `bash_timeout_ms` became the fixed 30 s blocking bash timeout with a 5 s probe for known-long commands; `max_steps` was dropped — turns have no step limit). Like commands (custom slash commands), `skills` is deliberately not implemented and will not be added back — oir is built around being lightweight and print-mode-first (see [Quick start](/docs/getting-started/)).
- Unknown top-level keys are ignored, as are unknown keys inside `providers` / `models` / `compat`; unknown keys inside closed maps such as `media_read` kinds are config errors. Type errors and invalid values (for example an unknown provider `api`, or a model pointing at an undefined provider) are config errors naming the file and key.
- The `--no-save` CLI flag has been removed.

## Appending to the system prompt

A harness can append a fixed block of text to the end of the **root session's** system prompt (after the preamble), verbatim, without rewriting the preamble itself. Pick one of two forms:

- `append_system_prompt`: an inline string.
- `append_system_prompt_file`: a file path; relative paths resolve against the directory holding that `config.json`, absolute paths are used as-is.

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "append_system_prompt_file": "persona.md"
}
```

Both keys in the same `config.json`, an empty `append_system_prompt_file` path, or an unreadable file is a config error naming the key and file; an empty `append_system_prompt` string or empty file content is the same as unset. Only the user layer may set them (trusted): setting either key in the untrusted project layer is a config error.

The appended text goes to the **root session only**: subagents spawned through `agent_prompt` still get the shared base system prompt (preamble), `<active_agent name="…"/>`, template body, `<codemode>`, and inherited `<project_context>` and `<cwd>`, without the append; see [Subagents](/docs/subagents/).

## Experimental keys

Keys prefixed with `experimental_` gate experimental features: off by default, and their behaviour may change between releases.

- `experimental_layerfs` (boolean, or `on` / `true` / `off` / `false`; `default: false`): when enabled, the root session's system prompt gains a small `<layerfs>` section between `<rules>` and `<codemode>` (main root session only: not passed to subagents, and `type: oir` peer sessions never get it). With LayerFS installed — `layerfs` on `PATH` and its release ships `skills/develop-in-layerfs/SKILL.md` next to `bin/` — the section points the model at that skill doc (read it first; `layerfs help <family> <call>` for per-command help), gives the recommended workflow (fork a task branch → edit → mount and test with `workspace exec` → commit → publish → clean up), names the session's caller (`oir_<session id>`), and states that LayerFS and git worktrees are mutually exclusive (do not use git worktrees while working in LayerFS). When `layerfs` is not found, the section instead tells the model to ask the user to install LayerFS with the official installer (`curl -fsSL https://raw.githubusercontent.com/Ephemeral-AI-Lab/layerfs/main/install.sh | sh`). Both the user and the project config layer may set the key; the section is rendered per session (it carries the session id), so a config that enables it skips the daemon's shared prebuilt root prompt.

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "experimental_layerfs": true
}
```

For all CLI flags see [CLI reference](/docs/cli/).
