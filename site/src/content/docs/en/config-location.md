---

title: Config location and schema
description: Config directory resolution, files in the directory, the project layer and the config.json JSON Schema.
order: 9
section: config
---

# Config location and schema

oir keeps user config, the event store and daemon state isolated per config directory; configuration itself has a user layer and a project layer. This page covers path resolution, directory contents, the project layer and the JSON Schema; for config keys and merge rules see the [Configuration guide](/docs/configuration/), and for CLI flags see the [CLI reference](/docs/cli/).

## Config directory resolution

First available in order:

1. `$OIR_CONFIG_DIR` (when non-empty; for normal commands, pointing at a missing directory is a config error naming `OIR_CONFIG_DIR`; `oir serve` skips `is_dir` and creates the directory on startup)
2. `$XDG_CONFIG_HOME/oir` (when `$XDG_CONFIG_HOME` is non-empty)
3. `$HOME/.config/oir` (when `$HOME` is non-empty)

When all three are unavailable, the user layer is not loaded, the event store falls back to the relative path `oir/oir.db`, and the daemon state directory falls back to `oir` under the system temp directory.

## Files in the config directory

- `config.json`: user-layer config (trusted). It may contain `api_key`, so keep it owner-only readable (`chmod 600` recommended; not enforced). Config at an old location is not migrated automatically.
- `oir.db`: SQLite event store. See [How it works](/docs/architecture/) for tables and migrations.
- `daemon.sock` / `daemon.pid` / `daemon.log`: local daemon Unix domain socket, pid, and log (if `daemon.log` exceeds 1 MiB at startup it is truncated to empty). When the socket candidate path exceeds 100 bytes it falls back to `/tmp/oir-<hash>.sock` (12 hex chars from the first 6 bytes of the config directory SHA-256). On Windows there is no socket file: the endpoint is the named pipe `\\.\pipe\oir-<hash>` (same hash), `oir serve status` prints the pipe name as `socket=`, and the name is released when the daemon exits. No OS-level sandbox is enabled on macOS, Linux, or Windows.
- `daemon.lock`: daemon startup lock (flock, kept on disk). Concurrent first calls serialize their connect check and bind under this lock, so only one daemon binds the socket and the rest exit after finding the live daemon.
- `agents/*.md`: global subagent template directory (loaded alongside project `<cwd>/.oir/agents/*.md`; same-named project templates override global ones; there is no built-in template, so an empty directory means no presets; both directories are fingerprinted in the daemon config cache key so template edits invalidate the cache; see [Subagents](/docs/subagents/)).
- `peers/*.md`: global peer template directory (loaded alongside project `<cwd>/.oir/peers/*.md`; same-named project templates override global ones and fail closed on parse errors; both directories are fingerprinted in the daemon config cache key just like `agents/*.md`, case-insensitive extension, following symlinks, dangling symlinks still fingerprinted; see [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/)).
- Global context file: in the config directory, the first readable regular UTF-8 file among `AGENTS.override.md` → `AGENTS.md` → `AGENTS.MD` → `CLAUDE.md` → `CLAUDE.MD`; it comes before context files from cwd and its ancestors and together they render `<project_context>`.
- The config directory is also the data directory: oversized tool output goes under `tool-output/<session>/`.

## Project layer

A project can put a project-layer config (untrusted) at `<cwd>/.oir/config.json`, loaded after the user layer:

- Ordinary keys override the user layer; `providers`, `models` and `media_read` merge key by key (same name overrides, other entries are kept); `mcp` accumulates across layers (user first, then project).
- Any removed key is a config error naming the file and key; unknown top-level keys are ignored.
- The project layer cannot set `append_system_prompt` or `append_system_prompt_file`; setting either is a config error saying only the user config layer is allowed.
- A project may also place project-level subagent templates at `<cwd>/.oir/agents/*.md` (see [Subagents](/docs/subagents/)) and project-level peer templates at `<cwd>/.oir/peers/*.md` (`type: acp` is allowed in the user-layer `peers/` only (project-layer peer templates are always rejected); both `peers/` directories are included in the daemon config cache fingerprint; see [Peer templates](/docs/peer-templates/)).
- Each model's `provider` is checked only after all layers merge, so a project model may use a user provider and vice versa.

## JSON Schema

The JSON Schema for `config.json` is hosted at <https://oir.qqntt.com/schema/config.schema.json> and written for draft 2020-12. Add `"$schema"` at the top level of `config.json` and editors will use it for completion and validation:

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "gpt-5"
}
```

- The `$schema` key itself is ignored by oir and does not affect runtime behavior.
- The schema validates JSON structure, types, enums and required fields, rejects every removed key, and checks the provider credential one-of, that `media_read` only accepts `image`, and that `append_system_prompt` and `append_system_prompt_file` cannot both appear; the top level and most objects allow unknown keys, while closed maps such as `thinkingLevelMap` and `media_read` reject unknown keys.
- The schema does not check cross-field or runtime semantics: whether `model` exists in `models`, whether a model's `provider` is defined, whether env vars referenced by `api_key_env` and MCP headers exist, whether the file named by `append_system_prompt_file` is readable, or whether `media_read.image` names a configured model; those are still checked at config load or session start/request time and error out.

Beyond config location, see the [Configuration guide](/docs/configuration/) for keys and the appended system prompt, and the [codemode sandbox](/docs/codemode/) for context-file loading and root prompt order.
