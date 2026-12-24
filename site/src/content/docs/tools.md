---

title: 内建工具
description: read、write、edit、bash 与 process 的行为，以及长输出落盘。
order: 5
section: capabilities
---

# 内建工具

模型可直接调用的本地工具是 read / write / edit / bash / process；codemode、子 agent 与 MCP 工具由 Turn 循环分发，分别见 [codemode](/zh/docs/codemode/)、[子 agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/)。

## 工具表

| 工具      | 行为                                                                                                      |
| --------- | --------------------------------------------------------------------------------------------------------- |
| `read`    | 读文本（支持 offset/limit）、列目录，或看图片（png/jpeg/gif/webp/bmp，≤5 MiB，以 image block 发给模型）。 |
| `write`   | 创建或覆盖文件，自动建父目录。                                                                            |
| `edit`    | 精确替换文本，默认要求唯一匹配（可选 `replace_all`）。                                                    |
| `bash`    | 在 cwd 内执行 shell；同步返回，或 `background: true` 立即返回后台 job 句柄。                              |
| `process` | 管理后台任务：`action` 取 `list` / `status` / `kill`。                                                    |

## 图片读取

`read` 读到图片文件（png / jpeg / gif / webp / bmp）时不按二进制拒绝，而是把图片以 image block 直接发给模型，文本部分是一行 `[image/<格式> image <路径>, <字节数>, <宽>x<高>]`（尺寸读不出时省略）。超过 5 MiB 的图片报错并写明上限。图片随 tool_result 存进会话、重放不丢；压缩摘要只保留文本。四家 wire 都会把 tool_result 的图片带给 provider：Anthropic 放在 tool_result content 数组，Completions 以 data URL 的 image_url part 跟在 tool 消息后，Responses 放进 function_call_output 的 parts，Gemini 以 inlineData 跟在 functionResponse 后。codemode 脚本里的 `tools.read` 读图只返回那行文本，不暴露 base64 数据。

## 后台任务

- 后台 shell job 最多 64 个；每个 job 独立进程组，stdout/stderr 合并到有界捕获，完成后回收。
- `bash` 带 `background: true` 时立即返回 `[job <id> pid <n>]` 句柄，不阻塞；`process` 的 `list` 列出 job，`status` 读取输出尾部（`tail_lines` 默认 50），`kill` 终止整个进程组。

## 长输出

本地工具输出超过 30,000 字节时，会把完整结果保存到数据目录下的文件，并返回中间截断的预览与落盘路径提示。

## 分发

向模型广告的工具面为 read / write / edit / bash / process / agent / codemode / list_mcp_resources / read_mcp_resource；其中 agent、codemode 与 MCP 工具由 Turn 循环分发，直接调用本地工具执行入口会返回提示错误。所有工具调用在分发前经过权限 gate，见 [权限](/zh/docs/permissions/)。
