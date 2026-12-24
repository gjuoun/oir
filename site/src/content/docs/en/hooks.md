---

title: Hooks
description: The six lifecycle events, shell hooks, hooks config, environment variables, and block/context semantics.
order: 10
section: capabilities
---

# Hooks

Hooks run external commands at fixed points in the Turn loop, using exit codes or JSON answers on stdout to block, rewrite or supplement context.

## The six events

| Event           | Timing                                              | Available answer fields |
| --------------- | --------------------------------------------------- | ----------------------- |
| `session_start` | First Turn of a session in this process             | `context`               |
| `user_prompt`   | Before the model sees the user message              | `block`, `context`      |
| `before_tool`   | Before a tool passes the permission gate            | `deny`, `input`         |
| `after_tool`    | After a tool runs, before the model sees the result | `content`, `append`     |
| `stop`          | When the agent is about to end the Turn             | `continue`              |
| `notification`  | Approval wait or Turn end (answer ignored)          | —                       |

## Config shape

The `hooks` config key is an object grouped by event name whose values are lists for that event; each entry is either a command string or a `{ command, matcher?, timeout_ms? }` object (`crates/oir/src/kernel/config/hooks.rs`):

```json
{
  "hooks": {
    "before_tool": [{ "command": "./guard.sh", "matcher": "bash|write", "timeout_ms": 5000 }]
  }
}
```

- `timeout_ms` defaults to 60,000, clamped to 1,000..=1,800,000.
- `matcher` is a pattern anchored on the tool name: empty or `*` matches everything, otherwise `|` separates alternatives and `*` is a wildcard; an invalid pattern degrades to exact equality.
- Hooks accumulate across config layers; hooks from the project `.oir/config.json` are untrusted and only run under a trusted allow rule or yolo mode, otherwise they are skipped and a notice is recorded.

## Shell execution and semantics

- Hooks run through a shell (`OIR_SHELL` → `SHELL` → `/bin/sh`), with the event payload written as JSON to stdin; environment variables provide `OIR_HOOK_EVENT`, `OIR_SESSION_ID`, `OIR_TOOL_NAME`, `OIR_FILE` (the `path` in the tool input) and `OIR_MESSAGE` (the payload's `message`).
- **exit 0**: success; when stdout is not JSON, on `session_start` / `user_prompt` it acts as `context`. JSON answer fields may contain `context`, `block` / `deny`, `input`, `content`, `append`, `continue`, and answers from multiple hooks are merged in order.
- **exit 2**: block — `before_tool` records `deny`, `user_prompt` records `block`, `stop` records `continue` (handing stderr back to the model to keep working), and `after_tool` records `append`.
- Other exit codes are recorded as a notice and ignored.
- `user_prompt` `block` rewinds head and ends the Turn; `context` is injected as a context event. `stop` `continue` is allowed at most 8 consecutive times. Under headless, Ask / Review have no approval channel and return an error tool_result directly.

Hook execution works alongside the [Turn state machine](/en/docs/architecture/) and the [permission gate](/en/docs/permissions/).
