---

title: Peer templates
description: "Where peer templates live and their frontmatter fields, with type: acp (agy, opencode) and type: oir (another oir session in the same daemon) examples."
order: 7
section: peer
---

# Peer templates

Each peer is defined by a markdown template: the file stem (without `.md`) is the peer name, and the body is the peer role prompt. Templates live in the `peers/` directory of the global config dir (default `~/.config/oir/peers/`; resolution rules in [Config location and schema](/docs/config-location/)), and project templates under `<cwd>/.oir/peers/*.md` override global ones with the same name.

Frontmatter is parsed strictly: an unknown field (including misspellings) or an unrecognized `type` fails that template file — it is excluded from the tool surface, `oir peers` lists it as an error row, and `peer_prompt` naming it reports the parse error, without affecting other templates or sessions.

The body is sent only with the first prompt of a session (role prompt + task as two messages); later prompts send only the task.

## Fields

| Field             | Meaning                                                                                                                                                 |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`            | Peer type (required): `acp` (external harness) or `oir` (another oir session in the same daemon)                                                        |
| `description`     | One-line summary (required); shown by `oir peers` and the tool description                                                                              |
| `model`           | Model id (optional), applied on connect in whatever way the harness supports; `type: oir` uses it to pick the other model                               |
| `effort` / `mode` | Effort / session mode (optional), applied only when the harness exposes matching config options; for `type: oir`, `effort` is the peer session's effort |
| `command`         | Harness launch argv (required for `type: acp`, must not be empty; not allowed for `type: oir`)                                                          |
| `env`             | Extra environment for the child process (map, optional, `type: acp`; not allowed for `type: oir`)                                                       |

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

Starts a new oir session in the same daemon with the template's `model` / `effort` as a peer: cwd is inherited from the parent session, the job id is the peer session id, and the body (role prompt) is sent together with the first task as the first turn's prompt; later turns send only the task. `model` and `effort` are optional (the default model applies when omitted); `command` / `mode` / `env` are not allowed and fail parsing. `oir peers` shows `-` in the command column for these templates.

```markdown
---

type: oir
description: another model in the same daemon (reviewer)
model: deepseek-flash
effort: high
---

You are a code reviewer. Complete the task you receive and finish with a short report.
```
