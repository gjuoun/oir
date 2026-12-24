---

title: Quick start
description: Install oir in one line with curl (or build from source), resolve the config directory, run a headless prompt, and use the local gate.
order: 1
section: start
---

# Quick start

oir is oi's Rust-native single-binary coding agent: it compiles to one executable, and configuration, the event store and credentials all live in the config directory.

## Install

No Rust toolchain needed — install with one curl line:

```bash
curl -fsSL https://oir.qqntt.com/install.sh | sh
```

Installs to `~/.local/bin/oir` by default; use `OIR_VERSION=0.0.1` to pick a version and `OIR_INSTALL_DIR=...` to override the install directory. Supports macOS arm64 and Linux x64/arm64; Intel Mac is not supported (no build).

## Build from source

The toolchain is pinned by `rust-toolchain.toml` (including the clippy / rustfmt components). From the repo root, run `cargo build --release` to build the release single binary:

```bash
cargo build --release
```

The artifact is the stripped single binary `target/release/oir` (about 4.6 MB); `cargo run -p oir -- --version` prints `oir 0.0.1`.

## Config directory

The config directory is resolved in this order:

1. `$OIR_CONFIG_DIR` (used when non-empty; errors if set but the directory does not exist)
2. `$XDG_CONFIG_HOME/oir`
3. `$HOME/.config/oir`

`config.json`, `projects.json`, `mcp.json` and the event store `oir.db` are all relative to that directory; when all three variables are unavailable the database falls back to the relative path `oir/oir.db`.

## Run

Headless mode passes the prompt with `-p/--print`:

```bash
OIR_CONFIG_DIR=~/.config/oir oir -p "Summarize the layout of this repository"
```

`--no-save` uses an in-memory event store `:memory:` and writes nothing to disk; it cannot be combined with `-c/--continue` or `-s/--session`:

```bash
OIR_CONFIG_DIR=/tmp/oir-smoke oir --no-save -p "read-only check of README.md"
```

For config keys and CLI flags see [Configuration](/en/docs/configuration/), and for the tool surface see [Tools](/en/docs/tools/).

## Local gate

From the repo root, run `bash scripts/check.sh` as the unified gate script (by default it runs fmt → clippy → test → check → features → lines300 → boundary in order):

```bash
bash scripts/check.sh           # all stages
bash scripts/check.sh test      # run only the named stage(s); multiple allowed
```

Each stage prints `ok <stage>` or `FAIL <stage>`; when everything passes it prints `gate ok` (exit 0), otherwise `gate FAILED` (exit 1).
