---

title: 子 agent
description: agent 工具、general/explore profile、fresh/fork、worktree、background 与并行/深度限制。
order: 7
section: capabilities
---

# 子 agent

`agent` 工具把自包含的任务委派给子 agent：子 agent 只看到任务（或按 `fork` 看到父对话），只回传一份最终报告。

## 调用形态

`crates/oir/src/kernel/subagent/payload.rs` 定义输入：必填 `task`，可选 `profile`、`context`（`fresh` / `fork`）、`background`、`isolation`（`none` / `worktree`）与 `output_schema`。

- **fresh**：子会话只拿到任务本身（默认）。
- **fork**：把父会话到派生当前 assistant turn 为止的整段历史作为子会话起点；需要父会话存在 assistant 事件。
- **background**：子 agent 先入队，不阻塞当前 step；step 边界的 `drain_background` 按 `max_parallel`（FIFO）启动排队任务，完成后把报告以 `agent_report` 事件追加到父会话。
- **worktree**：在 `<data dir>/worktrees/<repo>/<child_id>` 下用 `git worktree add -q -b oir/<child_id> <path> <HEAD>` 创建隔离工作区，子 agent 的 cwd 指向该 worktree。
- 前台子 agent 在当前 Turn 循环里递归运行，只把最终报告作为本次 `agent` 调用的结果回传父 Turn。

## 内置 profile

当前代码只注册两个内置 profile（`crates/oir/src/kernel/subagent/profile.rs`，`source: "builtin"`；自定义 frontmatter profile 未实现）：

| profile   | 工具与权限                                           | max_steps | 默认 context |
| --------- | ---------------------------------------------------- | --------- | ------------ |
| `general` | 继承父 agent 的工具与权限                            | 50        | `fresh`      |
| `explore` | 仅 `read` / `bash`，权限模式 readonly，`effort: low` | 40        | `fresh`      |

## 配置与限制

- `subagents`：`on`（默认）/ `explicit`（仅在用户明确要求委派时使用，工具描述会追加提示）/ `off`（禁止派生，直接报错）。
- `subagent_max_parallel` 默认 6，`subagent_max_depth` 默认 1（`crates/oir/src/kernel/subagent/limits.rs`）；深度从根 0 起算，达到 `max_depth` 即拒绝派生。
- 子会话以 `parent_session` / `spawn_event` / `agent` 字段关联父 Turn（见 [会话与事件存储](/docs/sessions/)）；派生与回收在 `crates/oir/src/kernel/turn/subagent.rs`。
