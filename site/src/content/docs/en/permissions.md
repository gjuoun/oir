---

title: Permissions
description: Permission modes ask / auto / yolo / read-only, allow/ask/deny rules, shell compound commands, write_roots and path protection.
order: 12
section: config
---

# Permissions

Every tool call passes through the single permission decision point `crates/oir/src/kernel/gate/check.rs` before dispatch: hard limits → rules (`deny > ask > allow`) → permission mode.

## Permission modes

| Mode        | Read                                 | Write                                                                                              | shell / MCP                                       |
| ----------- | ------------------------------------ | -------------------------------------------------------------------------------------------------- | ------------------------------------------------- |
| `ask`       | Auto-allowed, still subject to rules | Asks (returns an error tool_result under headless)                                                 | Asks                                              |
| `auto`      | Auto-allowed                         | Auto-allowed inside write roots unless protected; outside write roots or protected requires Review | Returns Review (no reviewer, treated as an error) |
| `yolo`      | Allowed                              | Allowed (hard limits and deny rules still apply)                                                   | Allowed (hard limits and deny rules still apply)  |
| `read-only` | Allowed                              | Always rejected                                                                                    | Always rejected                                   |

Headless has no prompter / reviewer, so Ask and Review both become error tool_results with a reason.

## Rule syntax

`permissions` is an object with `allow` / `ask` / `deny` lists, and rules are written `tool` or `tool(spec)` (`crates/oir/src/kernel/rules/mod.rs`):

- `tool` can use `*` wildcards (e.g. `mcp__github__*`).
- Path tools `read` / `write` / `edit`: `spec` is a globset pattern expanded relative to cwd (absolute paths and `~/` supported); `*` does not cross `/`.
- `bash`: `spec` is a command pattern where `*` matches any characters and a trailing ` *` also matches the bare prefix; compound commands (`&&`, `||`, `;`, `|`, newline) are split and checked segment by segment — allow must cover every segment, and if any segment hits deny the whole command is rejected; a command containing command substitution (`$(...)`, backticks, `<(...)`) is never allowed through allow (but can still be denied).
- `web_fetch`: `domain:host` (including subdomains); other tools just use the tool name.
- Decision order is `deny > ask > allow`, overriding the permission mode's default decision; rules never loosen the read-only hard limits. Auto mode ignores overly broad shell allow rules (`decide_reviewed`).

## Path protection and write roots

- **write_roots**: the write root is cwd by default; the `write_roots` config key appends directories (relative roots resolve against cwd). Writes outside write roots are decided by permission mode (auto requires Review).
- **Normalized paths**: paths first expand `~/` and resolve against cwd, then compare after resolving the realpath of the longest existing prefix, preventing symlink and `..` escapes.
- **sensitive**: `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.docker`, `~/.kube`, `~/.password-store`, `~/.local/share/keyrings`, plus `id_rsa` / `id_ed25519` and private-key `.pem` files: both reads and writes are rejected, and not even yolo can bypass them.
- **protected**: `.git` paths, `~/.config/oi`, `~/.config/fish` and shell / git config files such as `~/.bashrc`, `~/.zshrc`, `~/.gitconfig`: in auto mode these require Review even inside the write root.

## Shortcut flags

- `--read-only`: read-only mode, mutually exclusive with `-y` / `--yolo`.
- `-y, --yes`: auto mode (approval and the auto reviewer are not implemented; Review is treated as a rejection), mutually exclusive with `--read-only` / `--yolo`.
- `--yolo`: yolo mode, skips approval, but hard limits and deny rules still apply; mutually exclusive with `--read-only` / `-y`.

Permission-related config keys and merge order are in [Configuration guide](/en/docs/configuration/), and the full flag table in [CLI reference](/en/docs/cli/).
