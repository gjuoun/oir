---

title: 内建工具
description: read、media_read、write、edit、bash 与 process 六个本地工具，以及后台任务与长输出。
order: 2
section: capabilities
---

# 内建工具

模型顶层只看到 `codemode` 一个工具：下面的本地工具（以及 [Swarm 蜂群](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/) 工具）都在 codemode 脚本里用 `tools.<name>(args)` 调用，见 [codemode 沙箱](/zh/docs/codemode/)。在 [Host 模式](/zh/docs/host/) 下，文件与 shell 工作直接使用外部 harness 的原生工具，oir 只经 MCP 暴露六个委派工具（不暴露 shell / process 工具）。

| 工具         | 作用                                                                                                      |
| ------------ | --------------------------------------------------------------------------------------------------------- |
| `read`       | 读文本文件（`start_line` / `end_line` 选行，带行号）或列目录；图片文件会提示改用 `media_read`。           |
| `media_read` | 让模型看图片（png / jpeg / gif / webp / bmp）并回答关于图片的问题；过大的图片会自动缩小。                 |
| `write`      | 创建或覆盖文件，自动建父目录。                                                                            |
| `edit`       | 按 `edits: [{old_string, new_string}]` 精确替换文本；每条 `old_string` 必须唯一命中，全部成功或全部不改。 |
| `bash`       | 在 cwd 里执行 shell 命令；加 `background: true` 立即转成后台 job。                                        |
| `process`    | 查看或管理后台 job：`list` / `status` / `kill`。                                                          |

## 后台任务

`bash` 默认同步等待，最多 30 秒（已知耗时命令如 `cargo test/build/check/clippy`、`scripts/check.sh` 等为 5 秒探针）；到点还在跑会自动转成后台 job 继续运行。`background: true` 会立即返回 `[job <id> pid <n>]`。

后台 job 完成后，结果会在后续步骤以 `<bash-result job-id="…">` 注入，所以**不要轮询**，等它回来即可。`process` 只在要看输出、列任务或杀掉任务时用：`status` 读输出尾部，`kill` 终止整个进程组。`notify: false` 的后台任务完成时不唤醒会话，适合 server、watcher 这类常驻进程。

## 长输出

`read`、`bash`、`process`、`codemode` 与 MCP 结果超过 50,000 字节时，完整内容写到配置目录的 `tool-output/<session>/` 下，工具只返回首尾预览和文件路径（shell 类保留头 4 KiB / 尾 12 KiB，文件、codemode 与 MCP 类保留头 12 KiB / 尾 4 KiB）；用 `read` 翻页或 `bash` 检索继续看。`write` / `edit` 只回执改动，不设上限。
