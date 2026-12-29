---

title: Quick start
description: Install the lightweight single-binary oir runtime, configure a model and provider, and run your first print-mode prompt.
order: 1
section: start
---

# Quick start

oir is a lightweight Rust single-binary coding agent built for print mode: zero runtime dependencies, ~2 MB idle RSS, and fast startup. Installing it drops one executable on disk; configuration, the event store, and credentials live in the config directory (see [Config location and schema](/docs/config-location/)).

## Install

No Rust toolchain needed — install with one curl line:

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

Installs to `~/.local/bin/oir` by default; use `OIR_VERSION=0.0.12` to pick a version, `OIR_INSTALL_DIR=...` to override the install directory, and `OIR_RELEASES_URL=...` to override the release base URL (default `https://github.com/gjuoun/oir/releases`). Supports macOS arm64 and Linux x64; Intel Mac and Linux arm64 have no build. On Windows x64, skip this POSIX script: download `oir-windows-x64.exe` from [GitHub Releases](https://github.com/gjuoun/oir/releases) and put it on your PATH (the daemon uses a named pipe on Windows and creates no socket file; shell tools need `sh` on PATH, e.g. Git Bash or MSYS2).

| Platform    | v0.0.12 size (approx.) |
| ----------- | ---------------------- |
| macOS arm64 | 2.9 MB                 |
| Linux x64   | 4.2 MB                 |
| Windows x64 | 3.8 MB                 |

After installing, run `oir --version` to confirm the version; it currently prints `oir 0.0.12`. The install script also prints a next-step hint on success: run `oir init` to write a template config with placeholders, then fill in your provider, model, and API key (or write `config.json` yourself).

Uninstall: `curl -fsSL https://oir.qqntt.com/install.sh | sh -s -- --uninstall` stops the daemon first and then removes `~/.local/bin/oir` (honours `OIR_INSTALL_DIR`), leaving config and session data in `~/.config/oir` for you to delete yourself.

## Configure

Declare providers, models, and credentials in `config.json`; see [Config location and schema](/docs/config-location/) for directory resolution, contents, and JSON Schema. Add `$schema` for editor completion and validation:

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

On the first run, with no provider or model configured yet, a prompt command does not drop into interactive setup — it errors and points you at configuration instead:

- **Use `oir init`**: non-interactively writes a template config with placeholder values to `config.json` in the config directory and prints its path (changes nothing when a provider or model is already configured). Fill in your API key and model per the [Configuration guide](/docs/configuration/).
- **Write `config.json` yourself**: write the provider, model, and credential directly per the [Configuration guide](/docs/configuration/) or the example above (the env var named by `api_key_env` must be set).

## First prompt (print mode)

oir's core workflow is print mode (`-p` / `--print`): run one turn, emit output according to `--output-format`, and exit — built for scripts, CI, pipes, and upstream agents:

```bash
oir -p "Summarize the layout of this repository"
```

Structured output and reading a prompt from a file or stdin work the same way:

```bash
oir -p --output-format json "Inspect this directory and summarize it"
echo "turn TODO into notes.md" | oir -p --prompt-file -
```

Tool calls have no permission gate: file writes and shell commands execute directly. A single `-p` run woken by background jobs keeps running follow-up turns per wake round, with one result line per wake round (`json` prints one per round); an early `end_turn` with live jobs still fires stop hooks and `turn_end` notifications, while a `poll_limit` turn fires only `turn_end`.

Every run starts a new session by default. Continue where you left off with `-c` / `--continue` (the most recent session for the current directory), or name one with `--session <id>` (resume if it exists, create it with that id if not; without an id, start a new session):

```bash
cd ~/code/a && oir -p "look here"               # one-shot (print mode): new session, exit when done
cd ~/code/b && oir -p -c "keep going"           # one-shot: continue the latest session for this directory
cd ~/code/a && oir -p --session my-work "next"  # one-shot: open (or create) session my-work
```

Common flags and subcommands:

- `-p` / `--print`: one-shot mode; run one turn and exit (core workflow; requires a prompt or `--prompt-file`).
- `--output-format <text|json|stream-json>`: defaults to `text`; `json` and `stream-json` require `-p`.
- `--prompt-file <path>`: read the prompt from a file (`-` reads stdin, capped at 16 MiB).
- `-c` / `--continue`: continue the most recent session for the current directory (creating one when there is none).
- `-s` / `--session [<id>]`: with an id, resume or create that session; without an id, start a new session.
- `--work-dir <path>`: working directory for this run (session cwd and prompt/tool cwd; errors if missing or not a directory).
- `--model` / `--effort` / `--fast`: per-run overrides for model, reasoning effort, and fast mode.
- Session control subcommands: `oir session list`, `oir session show <id>`, `oir session steer|queue|stop <id> ...`.

### Interactive mode

Interactive mode is still available: omitting `-p` enters a terminal loop by default (`› ` prompt, one session, `exit` / Ctrl-D to quit, Ctrl+J / Shift+Enter for multiline input, Ctrl-C to cancel a turn or press twice to exit, full-width grey tool-call blocks `✓ <tool> <args>` / failures `✗`). Passing a positional prompt runs it first and then enters the loop. See [CLI reference](/docs/cli/) for details.

## Deliberately left out: skills and commands

oir deliberately does not implement skills (`SKILL.md` discovery and system prompt injection) or commands (custom slash commands). Because oir is built around being lightweight and print-mode-first, it does not need them — this is not a missing feature or a TODO, and there are no corresponding config keys or subcommands.

## Next steps

- All flags, output formats, and exit codes: [CLI reference](/docs/cli/)
- Tool surface and background jobs: [Built-in tools](/docs/tools/) and [codemode sandbox](/docs/codemode/)
- Parallel subagent orchestration: [Subagents](/docs/subagents/)
- Config directory, schema, and keys: [Config location and schema](/docs/config-location/) and [Configuration guide](/docs/configuration/)
- Calling an external coding harness (`type: acp`) as a colleague: [Peers](/docs/peers/) and [Peer templates](/docs/peer-templates/)
- Planned directions: [Roadmap](/docs/roadmap/)
