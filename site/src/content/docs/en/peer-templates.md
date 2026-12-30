---

title: Peer templates
description: "Where peer templates live and their frontmatter fields, with type: acp (agy, opencode) examples."
order: 7
section: peer
---

# Peer templates

Each peer is defined by a markdown template: the file stem (without `.md`) is the peer name, and the body is the peer role prompt. Templates live in the `peers/` directory of the global config dir (default `~/.oir/profile/default/peers/`; resolution and cache-fingerprint rules in [Config location and schema](/docs/config-location/)). Project templates under `<cwd>/.oir/peers/*.md` are always rejected (see Trust and security below), and a same-named project template overrides the global result.

Overrides are **fail-closed**: if a project template is rejected, that peer name errors instead of falling back to the global template.

Frontmatter is parsed strictly. A template that fails to parse is excluded from the tool surface. The parse rules and how errors appear are in the [Configuration guide](/docs/configuration/).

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
