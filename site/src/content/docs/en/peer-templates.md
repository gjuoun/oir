---

title: Peer templates
description: "Where peer templates live and their frontmatter fields, with type: acp (agy, opencode) examples."
order: 7
section: peer
---

# Peer templates

Each peer is defined by a markdown template: the file stem (without `.md`) is the peer name, and the body is the peer role prompt. Templates live in the `peers/` directory of the global config dir (default `~/.config/oir/peers/`; resolution and cache-fingerprint rules in [Config location and schema](/docs/config-location/)). Project templates under `<cwd>/.oir/peers/*.md` are always rejected (see Trust and security below), and a same-named project template overrides the global result.

Overrides are **fail-closed**: if a project template is rejected, that peer name errors instead of falling back to the global template.

Frontmatter is parsed strictly. Any of the following fails that template file — it is excluded from the tool surface, `oir peers` prints a `<name> ERROR <message>` row (still exiting 0), and `peer_prompt` naming it reports the parse error, without affecting other templates or sessions:

- Must start with `---` and close with `---`; the body becomes the role prompt.
- Unknown keys (including misspellings), unrecognized `type`, or missing required `description`.
- Non-empty lines without a colon, or duplicate keys.
- `env` must be a flow map (`env: {KEY: "value"}` or `env: {}`), and keys may be quoted (e.g. `{"FOO": "bar"}`); empty or blank values, duplicate keys, empty keys, comma holes, or block-style maps error.
- `command` must be a flow list whose first element (the program name) is non-empty; double-quoted strings support `\"` escaping, and `""` is allowed as an empty argv element; unquoted values containing `[ ] { }` and missing commas after a quoted value error.
- A template file must be a regular file (after resolving symlinks) of at most 1 MiB; two files in one directory whose names differ only by case (`foo.md` and `foo.MD`, or `Foo.md` and `foo.md`) all error and none is usable.
- `workdir` is no longer a template field: it is a `peer_prompt` call argument; writing `workdir:` in template frontmatter errors as an unknown key.
- Legacy `type: oir` template files were removed: they error with a migration hint — use a subagent template under `agents/*.md` instead.

First-turn prompt: the first `session/prompt` carries two text blocks (role prompt body + `task`; only the `task` block when the body is empty); later turns always send only `task`.

## Fields

| Field             | Meaning                                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `type`            | Peer type (required): `acp` (external harness)                                                                          |
| `description`     | One-line summary (required); shown by `oir peers` and the tool description                                              |
| `model`           | Model id (optional), applied on connect in whatever way the harness supports                                            |
| `effort` / `mode` | Effort / session mode (optional), applied only when the harness exposes matching config options                         |
| `command`         | Harness launch argv (flow list, required, first element non-empty; supports `\"` escaping and `""` empty argv elements) |
| `env`             | Extra environment for the child process (flow map such as `{KEY: "value"}` or `{}`, optional; empty/block style errors) |

## Trust and security

- Project templates under `<cwd>/.oir/peers/*.md` allow no peer templates at all: the only peer kind, `acp`, runs external commands with the daemon environment and belongs only in the user config dir `peers/`; a project-layer peer template is rejected as an ERROR (and overrides a same-named global template, fail-closed).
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
