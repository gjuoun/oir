---

title: Quick start
description: Install oir in one line with curl, write config.json to configure a model, and run your first headless prompt.
order: 1
section: start
---

# Quick start

oir is oi's Rust-native single-binary coding agent: installation gives you one executable, and configuration, the event store and credentials all live in the config directory (see [Config location and schema](/docs/config-location/) for the location).

## Install

No Rust toolchain needed — install with one curl line:

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

Installs to `~/.local/bin/oir` by default; use `OIR_VERSION=0.0.1` to pick a version and `OIR_INSTALL_DIR=...` to override the install directory. Supports macOS arm64 and Linux x64/arm64; Intel Mac is not supported (no build).

After installing, run `oir --version` to confirm the version; it currently prints `oir 0.0.1`.

## Configure

Declare the provider, model and credentials in `config.json`; see [Config location and schema](/docs/config-location/) for the config directory resolution, directory contents and JSON Schema. Use `$schema` to associate the schema for editor completion and validation:

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "group/flash",
  "providers": {
    "magpie": {
      "api": "openai-compatible",
      "base_url": "http://qinglong:3425/v1",
      "api_key_env": "MAGPIE_API_KEY"
    }
  },
  "models": {
    "group/flash": { "provider": "magpie", "reasoning": true }
  },
  "mcp": { "mcpServers": {} }
}
```

## First prompt

Headless mode passes the prompt with `-p/--print`:

```bash
oir -p "Summarize the layout of this repository"
```

Tool calls have no permission gate (OIR-90 removed the permission system): file writes and shell commands execute directly; a `before_tool` hook can still deny or rewrite a call. Example:

```bash
oir -p "turn TODO into notes.md"
```

`--no-save` uses an in-memory event store `:memory:` and writes nothing to disk; it cannot be combined with `-c/--continue` or `-s/--session`:

```bash
oir --no-save -p "read-only check of README.md"
```

## Next steps

For config location and schema see [Config location and schema](/docs/config-location/), for config keys and CLI flags see [Configuration](/docs/configuration/), and for the tool surface see [Tools](/docs/tools/).
