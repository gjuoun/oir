---

title: 内建工具
description: read、media_read、write、edit、bash、job_list、job_status、job_kill 与 process alias 本地工具，以及后台任务与长输出。
order: 2
section: capabilities
---

# 内建工具

模型顶层只看到 `codemode` 一个工具：下面的本地工具（以及 [子 Agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/) 工具）都在 codemode 脚本里用 `tools.<name>(args)` 调用，见 [codemode 沙箱](/zh/docs/codemode/)。

| 工具         | 作用                                                                                      |
| ------------ | ----------------------------------------------------------------------------------------- |
| `read`       | 读文本文件（`start_line` / `end_line` 选行，带行号）或列目录；图片文件改用 `media_read`。 |
| `media_read` | 让模型看图片（png / jpeg / gif / webp / bmp）并回答关于图片的问题。                       |
| `write`      | 创建或覆盖文件，自动建父目录。                                                            |
| `edit`       | 按 `edits: [{old_string, new_string}]` 精确替换文本，每条 `old_string` 必须唯一命中。     |
| `bash`       | 在 cwd 里执行 shell 命令；加 `background: true` 立即转成后台 job。                        |
| `job_list`   | 列出本会话的 job。                                                                        |
| `job_status` | 查看一个 job 的状态与输出尾部。                                                           |
| `job_kill`   | 终止一个 job。                                                                            |
| `process`    | `job_*` 的 alias，按 `action`（list/status/kill）路由；优先用 `job_*`。                   |

## 后台任务

`bash` 默认同步等待；超过等待时限仍在跑的命令会自动转成后台 job。`background: true` 会立即返回 `[job <id> pid <n>]`。后台 job 完成后，结果会以 `<bash-result job-id="…">` 出现在后续步骤里，所以不要轮询，等它回来即可。等待时限、轮询限额与 `notify: false` 的规则见 [工作原理](/zh/docs/architecture/)。

## 长输出

工具输出超过上限时，完整内容会写到配置目录的 `tool-output/<session>/` 下，工具只返回首尾预览和文件路径。用 `read` 翻页或用 `bash` 检索即可看全文。截断规则见 [工作原理](/zh/docs/architecture/)。
