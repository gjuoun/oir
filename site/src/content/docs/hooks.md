---

title: Hooks
description: 六个生命周期事件、shell hooks、hooks 配置、环境变量与 block/context 语义。
order: 10
section: capabilities
---

# Hooks

hooks 在 Turn 循环的固定点运行外部命令，用退出码或 stdout 的 JSON 答案阻断、改写或补充上下文。

## 六个事件

| 事件            | 时机                                           | 可用答案字段        |
| --------------- | ---------------------------------------------- | ------------------- |
| `session_start` | 本进程内会话的第一次 Turn（root）              | `context`           |
| `user_prompt`   | 模型看到用户消息之前                           | `block`、`context`  |
| `before_tool`   | 内建工具执行之前                               | `deny`、`input`     |
| `after_tool`    | 内建工具执行后、模型看到结果之前               | `content`、`append` |
| `stop`          | agent 准备结束 Turn 时                         | `continue`          |
| `notification`  | root Turn 结束（`kind: "turn_end"`，忽略答案） | —                   |

`before_tool` 与 `after_tool` 只环绕经 dispatch 的内建工具（`read` / `media_read` / `write` / `edit` / `bash` / `process`）；codemode 外层、`agent_prompt` / `agent_steer` / `agent_kill`（及遗留 `agent` 别名）与 MCP 调用不触发，脚本内层的内建工具调用会触发（codemode 内 `media_read` 的 `after_tool` 在图片读取阶段结束、视觉模型回答之前触发）。子 agent Turn 会继承 `hooks`：`user_prompt`、`before_tool`、`after_tool` 与 `stop` 都会在子 Turn 运行；`session_start` 与正常 `turn_end` 通知仅限 root Turn（`user_prompt` `block` 触发的 `turn_end` 通知未做深度检查）。`stop` 仅在 `stop_reason` 为 `"end_turn"` 时触发。

## 配置形状

`hooks` 配置键是按事件名分组对象，值是该事件的列表；每项可以是命令字符串，或 `{ command, matcher?, timeout_ms? }` 对象：

```json
{
  "hooks": {
    "before_tool": [{ "command": "./guard.sh", "matcher": "bash|write", "timeout_ms": 5000 }]
  }
}
```

- 事件名必须是上述六个之一，未知事件名报配置错误；每项的命令必须非空。
- `timeout_ms` 默认 60,000，夹在 1,000..=1,800,000 之间。
- `matcher` 是锚定在工具名上的 pattern：空或 `*` 匹配全部，否则按 `|` 分隔多个备选并支持 `*` 通配；非法 pattern 退化为精确相等；非工具事件（`session_start` / `user_prompt` / `stop` / `notification`）工具名为空，始终匹配。
- hooks 跨配置层累加；所有已配置 hook（包括项目层）直接运行，没有权限审批（OIR-90 删除了 permission 系统；hook 本身仍可用 `deny` 阻断工具）。

## shell 执行与语义

- hook 通过 shell `-c` 执行（`OIR_SHELL` → `SHELL` → Unix 为 `/bin/sh`、非 Unix 为 `sh`），事件 payload 以 JSON 写到 stdin，stdout 与 stderr 各上限 1 MiB；环境变量提供 `OIR_HOOK_EVENT`、`OIR_SESSION_ID`，以及相应字段存在时的 `OIR_TOOL_NAME`、`OIR_FILE`（工具输入里的 `path`）与 `OIR_MESSAGE`（payload 的 `message`）。
- **exit 0**：成功；stdout 以 `{` 开头且能解析为 JSON 时提取答案字段（`context`、`block` / `deny`、`input`、`content`、`append`、`continue`），否则按纯文本处理（在 `session_start` / `user_prompt` 作为 `context`，其他事件记为 notice）。多个 hook 的答案按顺序合并，`deny` / `block` 命中后停止后续 hook。
- **exit 2**：阻断——`before_tool` 记 `deny`、`user_prompt` 记 `block`、`stop` 记 `continue`（把 stderr 交回模型继续工作，stderr 为空时用 stdout，再否则用 `blocked by hook`）、`after_tool` 记 `append`；其他事件记为 notice。
- 其他退出码、超时或启动失败记为 notice 并忽略（注：只有 `session_start` / `user_prompt` / `stop` / `notification` 会把 notice 写入 `<hook-notice>` 事件；`before_tool` / `after_tool` 产生的 notice 会被丢弃）。
- `user_prompt` 的 `block` 会把 head 退回并结束 Turn；`context` 注入为 context 事件。`stop` 连续 `continue` 最多 8 次。

hook 运行与 [Turn 生命周期](/zh/docs/architecture/) 配合。
