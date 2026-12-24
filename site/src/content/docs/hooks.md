---

title: Hooks
description: 六个生命周期事件、shell hooks、hooks 配置、环境变量与 block/context 语义。
order: 10
section: capabilities
---

# Hooks

hooks 在 Turn 循环的固定点运行外部命令，用退出码或 stdout 的 JSON 答案阻断、改写或补充上下文。

## 六个事件

| 事件            | 时机                             | 可用答案字段        |
| --------------- | -------------------------------- | ------------------- |
| `session_start` | 本进程内会话的第一次 Turn        | `context`           |
| `user_prompt`   | 模型看到用户消息之前             | `block`、`context`  |
| `before_tool`   | 工具经过权限 gate 之前           | `deny`、`input`     |
| `after_tool`    | 工具执行后、模型看到结果之前     | `content`、`append` |
| `stop`          | agent 准备结束 Turn 时           | `continue`          |
| `notification`  | 审批等待或 Turn 结束（忽略答案） | —                   |

## 配置形状

`hooks` 配置键是按事件名分组对象，值是该事件的列表；每项可以是命令字符串，或 `{ command, matcher?, timeout_ms? }` 对象（`crates/oir/src/kernel/config/hooks.rs`）：

```json
{
  "hooks": {
    "before_tool": [{ "command": "./guard.sh", "matcher": "bash|write", "timeout_ms": 5000 }]
  }
}
```

- `timeout_ms` 默认 60,000，夹在 1,000..=1,800,000 之间。
- `matcher` 是锚定在工具名上的 pattern：空或 `*` 匹配全部，否则按 `|` 分隔多个备选并支持 `*` 通配；非法 pattern 退化为精确相等。
- hooks 跨配置层累加；来自项目 `.oir/config.json` 的 hook 是 untrusted，只有在 trusted allow 规则或 yolo 模式下才运行，否则跳过并记 notice。

## shell 执行与语义

- hook 通过 shell 执行（`OIR_SHELL` → `SHELL` → `/bin/sh`），事件 payload 以 JSON 写到 stdin；环境变量提供 `OIR_HOOK_EVENT`、`OIR_SESSION_ID`、`OIR_TOOL_NAME`、`OIR_FILE`（工具输入里的 `path`）与 `OIR_MESSAGE`（payload 的 `message`）。
- **exit 0**：成功；stdout 不是 JSON 时，在 `session_start` / `user_prompt` 作为 `context`。JSON 答案字段可含 `context`、`block` / `deny`、`input`、`content`、`append`、`continue`，多个 hook 的答案按顺序合并。
- **exit 2**：阻断——`before_tool` 记 `deny`、`user_prompt` 记 `block`、`stop` 记 `continue`（把 stderr 交回模型继续工作）、`after_tool` 记 `append`。
- 其他退出码记为 notice 并忽略。
- `user_prompt` 的 `block` 会把 head 退回并结束 Turn；`context` 注入为 context 事件。`stop` 连续 `continue` 最多 8 次。headless 下 Ask / Review 没有审批通道，直接返回错误 tool_result。

hook 运行与 [Turn 状态机](/docs/architecture/)、[权限 gate](/docs/permissions/) 配合。
