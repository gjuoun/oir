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

Installs to `~/.local/bin/oir` by default; use `OIR_VERSION=0.0.2` to pick a version, `OIR_INSTALL_DIR=...` to override the install directory, and `OIR_RELEASES_URL=...` to override the release base URL (default `https://github.com/gjuoun/oir/releases`). Supports macOS arm64 and Linux x64; Intel Mac and Linux arm64 have no build. On Windows x64, skip this POSIX script: download `oir-windows-x64.exe` from [GitHub Releases](https://github.com/gjuoun/oir/releases) and put it on your PATH (the daemon uses a named pipe on Windows and creates no socket file; the shell tools need `sh` on PATH, e.g. Git Bash or MSYS2).

After installing, run `oir --version` to confirm the version; it currently prints `oir 0.0.2`.

## Configure

Declare the provider, model and credentials in `config.json`; see [Config location and schema](/docs/config-location/) for the config directory resolution, directory contents and JSON Schema. Use `$schema` to associate the schema for editor completion and validation:

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "gpt-5",
  "providers": {
    "openai": {
      "api": "openai-compatible",
      "base_url": "https://api.openai.com/v1",
      "api_key_env": "OPENAI_API_KEY"
    }
  },
  "models": {
    "gpt-5": { "provider": "openai", "reasoning": true }
  },
  "mcp": { "mcpServers": {} }
}
```

On the first run, with no provider or model configured yet, a prompt command does not drop into interactive setup — it errors and points you at configuration instead. Either path works: humans run the interactive `oir setup` in a terminal (choose the API type, `base_url`, API key or env var name, and model id; it writes `config.json` in the config directory with mode 0600), while agents and scripts run the non-interactive `oir init`, which only writes a template with placeholder values to the same path and prints it — then fill in the API key and model per the [configuration docs](/docs/configuration/). With any provider or model already configured, neither command overwrites your config.

## First prompt

Headless mode takes the prompt as a positional argument:

```bash
oir "Summarize the layout of this repository"
```

Tool calls have no permission gate (OIR-90 removed the permission system): file writes and shell commands execute directly. Example:

```bash
oir "turn TODO into notes.md"
```

Session lifecycle and control use subcommands: `oir session new [PROMPT]`, `oir session continue [<id>] [PROMPT]`, `oir session list`, `oir session show <id>`, `oir session steer|queue|stop <id> ...`.

## Deliberately left out: skills and commands

oir deliberately does not implement skills (`SKILL.md` discovery and system prompt injection) or commands (custom slash commands). Because oir is a headless agent, it does not need them — this is not a missing feature or a TODO, and there are no corresponding config keys or subcommands.

## Next steps

For config location and schema see [Config location and schema](/docs/config-location/), for config keys and CLI flags see [Configuration](/docs/configuration/), and for the tool surface see [Tools](/docs/tools/).
