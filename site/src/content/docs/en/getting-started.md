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

`oir` is interactive by default: a prompt given runs first, then the loop starts (`› ` prompt, one session, `exit` / Ctrl-D quits); the prompt is a positional argument, and `-p` is the one-shot mode:

```bash
oir -p "Summarize the layout of this repository"
```

Tool calls have no permission gate (OIR-90 removed the permission system): file writes and shell commands execute directly. Example:

```bash
oir -p "turn TODO into notes.md"
```

Every run starts a new session by default; continue where you left off with `-c` / `--continue` (the most recent session for the current directory), or pick a session with `--session <id>` (resume it if it exists, create it with that id if not; without an id, start a new session):

```bash
cd ~/code/a && oir "look here"           # interactive by default: run this prompt, then the loop (new session)
cd ~/code/a && oir -c                   # continue the latest session for this directory
cd ~/code/b && oir -p -c "keep going"   # one-shot: run one turn and exit
cd ~/code/a && oir --session my-work    # open (or create) the session with id my-work
```

- `-p` / `--print`: one-shot mode, run one turn and exit (for scripts/agents), e.g. `oir -p "Summarize the layout of this repository"`.
- `-c` / `--continue`: continue the most recent session for the current directory (creating one when there is none).
- `-s` / `--session [<id>]`: with an id, resume that session (create it with that id if absent); without an id, start a new session.
- `--work-dir <path>`: working directory for this run (session cwd and prompt/tool cwd; errors if missing or not a directory).
- Default interactive mode (no `-p`): `› ` prompt loop on one session, `exit` / Ctrl-D quits, multiline input (Ctrl+J / Shift+Enter), Ctrl-C cancels a turn or press twice to exit, tool calls shown as full-width grey blocks (`✓ <tool> <args>`, failures `✗`), e.g. just run `oir`.
- `--model` / `--effort` and other flags work in both modes.
- Session control subcommands: `oir session list`, `oir session show <id>`, `oir session steer|queue|stop <id> ...`.

## Deliberately left out: skills and commands

oir deliberately does not implement skills (`SKILL.md` discovery and system prompt injection) or commands (custom slash commands). Because oir is a headless agent, it does not need them — this is not a missing feature or a TODO, and there are no corresponding config keys or subcommands.

## Next steps

For config location and schema see [Config location and schema](/docs/config-location/), for config keys and CLI flags see [Configuration](/docs/configuration/), and for the tool surface see [Tools](/docs/tools/).
