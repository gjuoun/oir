---

title: Permissions
description: Permission modes ask / auto / yolo / read-only, allow/ask/deny rules, shell compound commands, write_roots and path protection.
order: 12
section: config
---

# Permissions

Every tool call passes through the single permission decision point before dispatch: hard limits → rules (`deny > ask > allow`) → permission mode.

## Permission modes

| Mode        | Read                                 | Write                                                                                     | shell / MCP                                                          |
| ----------- | ------------------------------------ | ----------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| `ask`       | Auto-allowed, still subject to rules | Rejected (no interactive confirmation; returns an error tool result)                      | Rejected (no interactive confirmation; returns an error tool result) |
| `auto`      | Auto-allowed                         | Allowed inside write roots unless protected; outside write roots or protected is rejected | Rejected (Review, no reviewer)                                       |
| `yolo`      | Allowed                              | Allowed (hard limits and deny rules still apply)                                          | Allowed (hard limits and deny rules still apply)                     |
| `read-only` | Allowed                              | Always rejected                                                                           | Always rejected                                                      |

**oir only has print mode (`-p`); there is no interactive approval and no auto reviewer.** Ask and Review never stop to ask the user — they return an error tool result with a reason, for example `tool call blocked by the permission gate (ask): write out.txt`.

## Rule syntax

`permissions` is an object with `allow` / `ask` / `deny` lists, and rules are written `tool` or `tool(spec)`:

- `tool` can use `*` wildcards (e.g. `mcp__github__*`).
- Path tools `read` / `write` / `edit`: `spec` is a glob pattern expanded relative to cwd (absolute paths and `~/` supported); `*` does not cross `/`.
- `bash`: `spec` is a command pattern where `*` matches any characters and a trailing ` *` also matches the bare prefix; compound commands (`&&`, `||`, `;`, `|`, newline) are split and checked segment by segment — allow must cover every segment, and if any segment hits deny the whole command is rejected; a command containing command substitution (`$(...)`, backticks, `<(...)`) is never allowed through allow (but can still be denied).
- `web_fetch`: `domain:host` (including subdomains); the tool is not implemented (M2 dropped) and only its rule name remains in the permission gate; other tools just use the tool name.
- Decision order is `deny > ask > allow`, overriding the permission mode default decision; rules never loosen the read-only hard limits. Auto mode ignores overly broad shell allow rules.

## Path protection and write roots

- **write_roots**: the write root is cwd by default; the `write_roots` config key appends directories (relative roots resolve against cwd). Writes outside write roots are decided by permission mode (auto also rejects them as Review).
- **Normalized paths**: paths first expand `~/` and resolve against cwd, then compare after resolving the realpath of the longest existing prefix, preventing symlink and `..` escapes.
- **sensitive**: `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.docker`, `~/.kube`, `~/.password-store`, `~/.local/share/keyrings`, plus `id_rsa` / `id_ed25519` and private-key `.pem` files: both reads and writes are rejected, and not even yolo can bypass them.
- **protected**: `.git` / `.oi` / `.oir` path components, `~/.config/oi`, `~/.config/oir`, `~/.config/fish`, the config directory pointed to by `OIR_CONFIG_DIR`, and shell / git config files such as `~/.bashrc`, `~/.zshrc`, `~/.gitconfig`: in auto mode these are rejected as Review even inside the write root (no reviewer).

## Shortcut flags

- `--read-only`: read-only mode, rejects writes, shell and MCP; mutually exclusive with `-y` / `--yolo`.
- `-y, --yes`: auto mode (not interactive approval: writes inside write roots and not protected are allowed; outside write roots, protected paths, shell and MCP return a Review error); mutually exclusive with `--read-only` / `--yolo`.
- `--yolo`: yolo mode, allows writes, shell and MCP, but hard limits (sensitive paths, etc.) and deny rules still apply; mutually exclusive with `--read-only` / `-y`.

Permission-related config keys and merge order are in [Configuration guide](/docs/configuration/), and the full flag table in [CLI reference](/docs/cli/).
