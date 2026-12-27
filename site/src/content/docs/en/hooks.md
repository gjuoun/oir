---

title: Hooks
description: The six lifecycle events, shell hooks, hooks config, environment variables, and block/context semantics.
order: 10
section: capabilities
---

# Hooks

Hooks run external commands at fixed points in the Turn loop, using exit codes or JSON answers on stdout to block, rewrite or supplement context.

## The six events

| Event           | Timing                                                       | Available answer fields |
| --------------- | ------------------------------------------------------------ | ----------------------- |
| `session_start` | First Turn of a session in this process (root)               | `context`               |
| `user_prompt`   | Before the model sees the user message                       | `block`, `context`      |
| `before_tool`   | Before a built-in tool executes                              | `deny`, `input`         |
| `after_tool`    | After a built-in tool runs, before the model sees the result | `content`, `append`     |
| `stop`          | When the agent is about to end the Turn                      | `continue`              |
| `notification`  | Root Turn end (`kind: "turn_end"`, answer ignored)           | —                       |

`before_tool` and `after_tool` only wrap built-in tools going through dispatch (`read` / `media_read` / `write` / `edit` / `bash` / `process`); the outer codemode call, `agent_prompt` / `agent_steer` / `agent_kill` and MCP calls do not trigger them, while built-in calls inside scripts do.

## Config shape

The `hooks` config key is an object grouped by event name whose values are lists for that event; each entry is either a command string or a `{ command, matcher?, timeout_ms? }` object:

```json
{
  "hooks": {
    "before_tool": [{ "command": "./guard.sh", "matcher": "bash|write", "timeout_ms": 5000 }]
  }
}
```

- The event name must be one of the six above; unknown event names are config errors, and each entry's command must be non-empty.
- `timeout_ms` defaults to 60,000, clamped to 1,000..=1,800,000.
- `matcher` is a pattern anchored on the tool name: empty or `*` matches everything, otherwise `|` separates alternatives and `*` is a wildcard; an invalid pattern degrades to exact equality.
- Hooks accumulate across config layers and every configured hook runs directly, including project-layer hooks; there is no permission approval (OIR-90 removed the permission system; hooks can still `deny` a tool call).

## Shell execution and semantics

- Hooks run through a shell (`OIR_SHELL` → `SHELL` → `/bin/sh`), with the event payload written as JSON to stdin; environment variables provide `OIR_HOOK_EVENT`, `OIR_SESSION_ID`, and, when the corresponding fields exist, `OIR_TOOL_NAME`, `OIR_FILE` (the `path` in the tool input) and `OIR_MESSAGE` (the payload's `message`).
- **exit 0**: success; when stdout is not JSON, on `session_start` / `user_prompt` it acts as `context`, and on other events it is recorded as a notice. JSON answer fields may contain `context`, `block` / `deny`, `input`, `content`, `append`, `continue`; answers from multiple hooks are merged in order, and a `deny` / `block` stops later hooks for that event.
- **exit 2**: block — `before_tool` records `deny`, `user_prompt` records `block`, `stop` records `continue` (handing stderr back to the model to keep working; when stderr is empty it falls back to stdout, then to `blocked by hook`), and `after_tool` records `append`; other events record a notice.
- Other exit codes, timeouts or spawn failures are recorded as a notice and ignored.
- `user_prompt` `block` rewinds head and ends the Turn; `context` is injected as a context event. `stop` `continue` is allowed at most 8 consecutive times.

Hook execution works alongside the [Turn lifecycle](/docs/architecture/).
