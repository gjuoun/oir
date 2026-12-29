---

title: Peer templates
description: "Where peer templates live and their frontmatter fields, with type: acp (agy, opencode) and type: oir (another oir session in the same daemon) examples."
order: 7
section: peer
---

# Peer templates

Each peer is defined by a markdown template: the file stem (without `.md`) is the peer name, and the body is the peer role prompt. Templates live in the `peers/` directory of the global config dir (default `~/.config/oir/peers/`; resolution and cache-fingerprint rules in [Config location and schema](/docs/config-location/)), and project templates under `<cwd>/.oir/peers/*.md` override global ones with the same name (both directories enter the daemon config cache fingerprint; extension matching is case-insensitive, symlinks are followed, and dangling symlinks still enter the fingerprint).

Overrides are **fail-closed**: if a project template fails to parse, that peer name errors instead of falling back to the global template; if the global template fails but the project template is valid, the project template wins.

Frontmatter is parsed strictly. Any of the following fails that template file — it is excluded from the tool surface, `oir peers` prints a `<name> ERROR <message>` row (still exiting 0), and `peer_prompt` naming it reports the parse error, without affecting other templates or sessions:

- Must start with `---` and close with `---`; the body becomes the role prompt.
- Unknown keys (including misspellings), unrecognized `type`, or missing required `description`.
- Non-empty lines without a colon, or duplicate keys.
- For `type: acp`, `env` must be a flow map (`env: {KEY: "value"}` or `env: {}`), and keys may be quoted (e.g. `{"FOO": "bar"}`); empty or blank values, duplicate keys, empty keys, comma holes, or block-style maps error.
- For `type: acp`, `command` must be a flow list whose first element (the program name) is non-empty; double-quoted strings support `\"` escaping, and `""` is allowed as an empty argv element; unquoted values containing `[ ] { }` and missing commas after a quoted value error.
- A template file must be a regular file (after resolving symlinks) of at most 1 MiB; two files in one directory whose names differ only by case (`foo.md` and `foo.MD`, or `Foo.md` and `foo.md`) all error and none is usable.
- `type: oir` allows only `type`, `description`, `model`, and `effort`; `command`, `mode`, or `env` errors.

First-turn prompt composition depends on the peer type; later turns always send only `task`:

- `type: acp`: the first `session/prompt` carries two text blocks (role prompt body + `task`; only the `task` block when the body is empty).
- `type: oir`: the first turn joins the role prompt and `task` into one prompt (`role` + blank line + `task`; only `task` when the body is empty).

## Fields

| Field             | Meaning                                                                                                                                                                                                                                                                                           |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`            | Peer type (required): `acp` (external harness) or `oir` (another oir session in the same daemon)                                                                                                                                                                                                  |
| `description`     | One-line summary (required); shown by `oir peers` and the tool description                                                                                                                                                                                                                        |
| `model`           | Model id (optional), applied on connect in whatever way the harness supports; `type: oir` uses it to pick the other model                                                                                                                                                                         |
| `effort` / `mode` | Effort / session mode (optional), applied only when the harness exposes matching config options; for `type: oir`, `effort` is the peer session's effort                                                                                                                                           |
| `command`         | Harness launch argv (flow list, required for `type: acp`, first element non-empty; supports `\"` escaping and `""` empty argv elements; not allowed for `type: oir`)                                                                                                                              |
| `env`             | Extra environment for the child process (flow map such as `{KEY: "value"}` or `{}`, optional, `type: acp`; empty/block style errors; not allowed for `type: oir`)                                                                                                                                 |
| `workdir`         | Working directory for a new job (optional, allowed for both `type: acp` and `type: oir`); relative paths resolve against the calling session's cwd and must already exist; overridden by the `peer_prompt` `workdir` argument, otherwise inherits the parent session cwd; ignored on continuation |

## Trust and security

- Project templates under `<cwd>/.oir/peers/*.md` allow `type: oir` only (prompt-only). `type: acp` templates run external commands with the daemon environment and are only allowed in the user config dir `peers/`; a project-layer `type: acp` template is rejected as an ERROR. Same-named project `type: oir` templates still override global ones.
- `type: acp` child processes inherit the daemon's environment, then layer the template's `env` on top.

## `type: acp`: external harnesses

Talk to an external coding harness over ACP (stdio JSON-RPC): oir spawns `command`, runs `initialize` / `session/new`, applies `model` / `effort` / `mode` through the config options the harness exposes, then sends `session/prompt`.

agy (verified):

```markdown
---

type: acp
command: ["agy", "acp", "--dangerously-skip-permissions"]
model: gemini-helium-low
description: agycode (helium low)
---

You are an implementation engineer. Complete the task you receive and finish with a short report.
```

opencode (verified):

```markdown
---

type: acp
command: ["opencode", "acp"]
model: magpie/group/flash
mode: build
description: opencode writes code and runs tests
---

You are an implementation engineer. Change the code directly and finish with a short report.
```

## `type: oir`: another oir session

Starts a new normal root oir session in the same daemon with the template's `model` / `effort` as a peer: cwd comes from `workdir` (call argument > template `workdir` > parent session), and the job id is the peer session id (visible in `oir session list` with DB `sessions.agent` set to `peer:<template name>` (title `peer <template name>`), skipped by `oir -c`, and declaring no peer tools inside), and the body (role prompt) is joined with the first `task` into one prompt (`role` + blank line + `task`; only `task` when the body is empty); later turns send only `task`. `model` and `effort` are optional (the config's global `model` / `effort` defaults apply when omitted); `command` / `mode` / `env` are not allowed and fail parsing. `oir peers` shows no cmd segment for these templates.

```markdown
---

type: oir
description: another model in the same daemon (reviewer)
model: deepseek-flash
effort: high
---

You are a code reviewer. Complete the task you receive and finish with a short report.
```
