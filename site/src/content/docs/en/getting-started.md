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

On the first run, with no provider or model configured yet, a prompt command does not drop into interactive setup — it errors and points you at configuration instead. Either path works: humans run the repeatable interactive `oir setup` — each run asks for the API type, provider name (an existing name prompts you to rename it or type `overwrite`), `base_url`, and API key or env var name, then fetches that provider's model list and requires selecting at least one model (indices such as `1,3,5`; on a failed or empty fetch it falls back to comma-separated model ids), appending the provider and chosen models to `config.json` in the config directory (mode 0600) while keeping other providers, models and keys; agents and scripts run the non-interactive `oir init`, which only writes a template with placeholder values to the same path and prints it — with a provider or model already configured it changes nothing — then fill in the API key and model per the [configuration docs](/docs/configuration/).

## First prompt

Headless mode takes the prompt as a positional argument:

```bash
oir "Summarize the layout of this repository"
```

Tool calls have no permission gate (OIR-90 removed the permission system): file writes and shell commands execute directly. Example:

```bash
oir "turn TODO into notes.md"
```

The default is **directory mode**: one session per directory (auto-created on first use, then reused by later runs in that directory). `-g` / `--global` shares one global session across all directories and appends a `cwd changed: <old> → <new>` message when the directory differs from the previous turn (global mode only):

```bash
cd ~/code/a && oir -g "look here"
cd ~/code/b && oir --global "which directory is this?"   # same global session, plus a cwd changed message
cd ~/code/a && oir -g --new "start over"                  # reset the global session
```

- `--new`: start a fresh session (a new session for this directory, or resets the global session with `-g`).
- `--session <id>`: use that session (resume if it exists, create it with that id if not).
- `--work-dir <path>`: working directory for this run (session cwd and prompt/tool cwd; errors if missing or not a directory).
- `-i` / `--interactive`: interactive mode (`› ` prompt loop on one session, `exit` / Ctrl-D quits, tool calls print `✓ <tool> {params}` truncated to the terminal width), e.g. `oir -i`.
- `--model` / `--effort` and other flags work in both modes.
- Session control subcommands: `oir session list`, `oir session show <id>`, `oir session steer|queue|stop <id> ...`.

## Deliberately left out: skills and commands

oir deliberately does not implement skills (`SKILL.md` discovery and system prompt injection) or commands (custom slash commands). Because oir is a headless agent, it does not need them — this is not a missing feature or a TODO, and there are no corresponding config keys or subcommands.

## Next steps

For config location and schema see [Config location and schema](/docs/config-location/), for config keys and CLI flags see [Configuration](/docs/configuration/), and for the tool surface see [Tools](/docs/tools/).
