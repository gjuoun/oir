---

title: Quick start
description: Install oir in one line with curl, resolve the config directory, and run your first headless prompt.
order: 1
section: start
---

# Quick start

oir is oi's Rust-native single-binary coding agent: installation gives you one executable, and configuration, the event store and credentials all live in the config directory.

## Install

No Rust toolchain needed — install with one curl line:

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

Installs to `~/.local/bin/oir` by default; use `OIR_VERSION=0.0.1` to pick a version and `OIR_INSTALL_DIR=...` to override the install directory. Supports macOS arm64 and Linux x64/arm64; Intel Mac is not supported (no build).

After installing, run `oir --version` to confirm the version; it currently prints `oir 0.0.1`.

## First prompt

Headless mode passes the prompt with `-p/--print`:

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "Summarize the layout of this repository"
```

The default permission mode is `ask`: reads are auto-allowed, while file writes and shell commands are rejected (headless has no interactive confirmation). To write files or run commands, add `-y` (auto mode) or `--yolo`, or allow them in `permissions.allow`:

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "turn TODO into notes.md" -y
```

See [Permissions](/docs/permissions/) for modes and rule details.

`--no-save` uses an in-memory event store `:memory:` and writes nothing to disk; it cannot be combined with `-c/--continue` or `-s/--session`:

```bash
OIR_CONFIG_DIR=/tmp/oir-smoke oir --no-save -p "read-only check of README.md"
```

## Config directory

The config directory is resolved in this order:

1. `$OIR_CONFIG_DIR` (used when non-empty; errors if set but the directory does not exist)
2. `$XDG_CONFIG_HOME/oir`
3. `$HOME/.config/oir`

`config.json` and the event store `oir.db` are both relative to that directory; the local daemon's `daemon.sock`, `daemon.pid` and `daemon.log` also live there (when all three variables are unavailable the database falls back to the relative path `oir/oir.db`). Models and MCP servers are declared in `config.json` too:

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

## Next steps

For config keys and CLI flags see [Configuration](/docs/configuration/), and for the tool surface see [Tools](/docs/tools/).
