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

| Key                                                  | Default / values                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ---------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `model`                                              | Default model id (the `model` key is the default model), must be a configured `models` id; `-m` overrides the selection. With no `model` / `-m`, starting a session reports `no model configured` and lists the configured ids (also saying when no models are configured); an unknown model errors and lists the configured ids.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `providers`                                          | Provider declarations: required `api`, one of the four values (trimmed and lowercased while parsing, see [Models and providers](/docs/models/)), required non-empty `base_url`, and either `api_key` or `api_key_env`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `models`                                             | Model declarations: required `provider`, which must name a defined provider after all layers merge; optional `name` / `reasoning` / `efforts` / `fast` / `fast_tier` / `contextWindow` / `maxTokens` / `input` / `cost` / `thinkingLevelMap` / `compat`, see [Models and providers](/docs/models/).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `mcp`                                                | MCP server list (three transports: stdio / http / sse; top-level `servers` in the object, `mcpServers` also accepted; `servers` wins when both exist), accumulated across layers; see [MCP](/docs/mcp/).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `session` / `continue_last`                          | Session id and continue-latest-session switch (the CLI starts a new session by default, `-c/--continue` continues the latest session for the cwd, `--session <id>` picks/creates a session); non-text `--output-format` requires `-p`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `max_tokens`                                         | Single-output cap, where `default: 0` falls back to the model's `maxTokens` (`default: 16384` when the model sets none).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `effort` / `fast`                                    | `effort` is the default reasoning effort (non-empty string, `default: high`; `--effort` overrides it); `fast` takes a bool or `on` / `true` / `off` / `false` (`default: false`). Prompt cache retention has no config key: set the runtime environment variable `PI_CACHE_RETENTION=long` for long retention, unset means short (see [Models and providers](/docs/models/)).                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `subagents` / `subagent_max_parallel`                | `subagents` takes `on` (`default: on`) / `explicit` (case-sensitive), also accepting boolean `true`=`on`; `false` or `"off"` is a config error (`subagents cannot be disabled: remove all agent templates to hide the agent tools`); `explicit` adds no hard restriction, but appends a hint to `agent_prompt`'s description asking to use it only on explicit request; `subagent_max_parallel` `default: 20` (≥1); subagents cannot nest: a subagent session declares no `agent_*` / `peer_*` tools (OIR-175 rule 14), and the `subagent_max_depth` config key was removed (its presence is a config error); there is no built-in template — templates come only from user files (see [Config location and schema](/docs/config-location/) and [Subagents](/docs/subagents/)); with no template files the three `agent_*` tools are not declared. |
| `peer_max_parallel`                                  | Cap on simultaneously running peer jobs, `default: 10` (≥1), independent of `subagent_max_parallel`; at the cap a new or continuing `peer_prompt` errors immediately instead of queueing; see [Peers](/docs/peers/) for peer templates and tools.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `media_read`                                         | Per-kind model override map: only the `image` kind is accepted (other kinds are config errors), and values must be non-empty model ids; `media_read` uses that model for one fresh model request and the model must exist in `models` (otherwise session start errors naming `media_read.image`); when unset it falls back to the session model, and a model whose `input` lacks image makes the tool error.                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `append_system_prompt` / `append_system_prompt_file` | Text inserted into the **root session's** system prompt after the `&lt;codemode&gt;` section (before `&lt;project_context&gt;` and `&lt;cwd&gt;`); see below. Not passed to subagents.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |

- `db`, `budget_usd`, `auto_mode`, `compact_threshold`, `bash_timeout_ms`, `max_steps`, `prompt_cache`, top-level `base_url` and `permission_mode` / `mode` / `permissions` / `write_roots` / `skills` are removed; any of them in `config.json` is a config error naming the key (`compact_threshold` now derives from the model's `contextWindow` and effective output cap; `bash_timeout_ms` became the fixed 30 s blocking bash timeout with a 5 s probe for known-long commands; `max_steps` was dropped — turns have no step limit; migrate `prompt_cache` by deleting the key: use the runtime environment variable `PI_CACHE_RETENTION=long` for long retention and the per-model `compat.promptCacheKeyMode` for `prompt_cache_key`; there is no retention config key — retention is resolved at runtime). Like commands (custom slash commands), `skills` is deliberately not implemented and will not be added back — oir is built around being lightweight and print-mode-first.
- Unknown top-level keys are ignored, as are unknown keys inside `providers` / `models` / `compat`; unknown keys inside closed maps such as `media_read` kinds are config errors. Type errors and invalid values (for example an unknown provider `api`, or a model pointing at an undefined provider) are config errors naming the file and key.
- The `--no-save` CLI flag has been removed.
- The legacy `type: oir` peer templates were removed. Their files error with a migration hint: use a subagent template under `agents/*.md` instead (see [Peer templates](/docs/peer-templates/)).

## Subagent template fields

A template is a markdown file with frontmatter, stored at `<config dir>/agents/*.md` or `<cwd>/.oir/agents/*.md`. A project template overrides a same-named global one. The file name without `.md` is the preset name, and the body becomes the subagent's system prompt.

- `description` (required): one-line summary listed under `agent_prompt`'s available presets.
- `model` (optional): model id override. Defaults to the parent session's model.
- `effort` (optional): reasoning effort override. Defaults to the parent turn.
- `context` (optional): `fresh` or `fork`. Default `fresh`.
- `tools` (optional): inner-tool allowlist, either a flow list such as `[read, bash]` or comma-separated names. Covers built-ins and `mcp__*`. Omitted allows all tools.
- Unknown keys are ignored.

A new job must pass `preset`. Continuing a finished job may omit it. For how presets are used, see [Subagents](/docs/subagents/).

## Peer template parse rules

Peer template frontmatter is parsed strictly. If any of the following applies, that template file fails to parse. The peer is left out of the tool surface, `oir peers` lists `<name> ERROR <message>` (the exit code stays 0), and `peer_prompt` naming it reports the parse error. Other templates and sessions are not affected.

- Must start with `---` and close with `---`. The body becomes the role prompt.
- Unknown keys (including misspellings), an unrecognized `type`, or a missing required `description`.
- Non-empty lines without a colon, or duplicate keys.
- `env` must be a flow map (`env: {KEY: "value"}` or `env: {}`). Keys may be quoted, for example `{"FOO": "bar"}`. Empty or blank values, duplicate keys, empty keys, comma holes, and block-style maps are errors.
- `command` must be a flow list whose first element (the program name) is non-empty. Double-quoted strings support `\"` escaping, and `""` is allowed as an empty argv element. An unquoted value containing `[ ] { }`, or a missing comma after a quoted value, is an error.
- A template file must be a regular file (after resolving symlinks) of at most 1 MiB. Two files in one directory whose names differ only by case (for example `foo.md` and `foo.MD`) all error, and none is usable.
- `workdir` is not a template field. It is a `peer_prompt` call argument. Writing `workdir:` in template frontmatter errors as an unknown key.
- The legacy `type: oir` template files were removed. They error with a migration hint: use a subagent template under `agents/*.md` instead.

For the full field list and examples, see [Peer templates](/docs/peer-templates/).

## Config value resolution

Every string-valued config entry (`model` / `session` / `effort`, a provider's `base_url` and `api_key`, and an MCP server's `command`, `url`, `args`, plus `env` / `headers` values) is resolved at config load by the same three forms:

- **Literal string**: an ordinary string is used as-is.
- **`${NAME}` interpolation**: a string may embed variable references (several times, in the middle of text), replaced at load with the same-named environment variable's value. Names must match `[A-Za-z_][A-Za-z0-9_]*`; an unclosed `${`, an invalid name, or an unset variable is a config error naming the key.
- **`!command`**: a value starting with `!` runs the rest as a shell command (`sh -c` on Unix, `cmd /C` on Windows) at load; stdout is trimmed and used, with a 10-second timeout. An empty command, a spawn failure, a non-zero exit, or a timeout is a config error.

Values must be strings: an object value (the old env-reference object) is no longer accepted and errors, pointing at the string forms `"${VAR}"`, `"!command"`, or a literal.

## mcp transport rules

The value of the `mcp` key is a JSON object. Its top level is `servers`, which also accepts `mcpServers`; when both exist, `servers` wins. Server names may use only `[A-Za-z0-9-]`. The `type` field selects the transport, and `transport` is accepted as an alias:

- `stdio`: a local child process. `command` is required. `args` is an array of strings (default empty). `env` is an object whose values are strings resolved by the three forms above (literal, interpolation, or `!command`; a missing variable or failed command is an error; names must be non-empty and contain no `=` or NUL). If `type` is omitted and `command` is present, the transport is inferred as stdio.
- `http`: streamable HTTP. The spellings `streamable-http` and `streamableHttp` are also accepted, and it is the default when `type` is omitted. `url` is required. `headers` works as below.
- `sse`: legacy HTTP+SSE. `url` and `headers` follow the same rules as `http`.

General rules:

- `url` must be an http(s) URL. Plain `http://` is allowed for any host.
- One server may not set both `url` and `command`. An unknown `type`, a stdio server without `command`, an http/sse server without `url`, and malformed `args` or `env` values are config errors. `headers` applies only to http/sse, and `args`/`env` only to stdio.
- A `headers` value must be a string and resolves by the three forms above (literal, interpolation, or `!command`); object values are errors.

For examples and tool naming, see [MCP](/docs/mcp/).

## Appending to the system prompt

A harness can insert a fixed block of text into the **root session's** system prompt after the `&lt;codemode&gt;` section (before `&lt;project_context&gt;` and `&lt;cwd&gt;`), verbatim, without rewriting the preamble itself. Pick one of two forms:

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

For all CLI flags see [CLI reference](/docs/cli/).
