---

title: 内建工具
description: read、write、edit、bash 与 process 的行为，以及长输出落盘。
order: 5
section: capabilities
---

# 内建工具

模型顶层只声明 `codemode` 一个工具；本地工具 read / write / edit / bash / process、子 agent 与 MCP 工具都通过 codemode 脚本调用，分别见 [codemode](/zh/docs/codemode/)、[子 agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/)。

## 工具表

| 工具         | 行为                                                                                                                                                                                                                                                                    |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | 读文本（`start_line`/`end_line` 含尾、越界 clamp、倒序自动交换；输出锚行 `<path>#L<a>-<b>[ of <total>]` + 右对齐行号；单行 2000 字符、响应 50,000 字符截断；>50 MiB、document 扩展名、binary 拒绝）或列目录；图片文件（png/jpeg/gif/webp/bmp）报错并指向 `media_read`。 |
| `media_read` | 看图片（png/jpeg/gif/webp/bmp，pi 管线处理）并回答问题：发一次新的模型请求（图片 block + query），返回模型文本回答；query 可选（默认 "Describe this image."）；非图片报错。                                                                                             |
| `write`      | 创建或覆盖文件，自动建父目录。                                                                                                                                                                                                                                          |
| `edit`       | 按 `edits: [{old_string, new_string}, …]` 数组精确替换文本：每条 old_string 唯一命中、区间互不重叠、空 new_string 删除、全有或全无。                                                                                                                                    |
| `bash`       | 在 cwd 内执行 shell；同步返回，或 `background: true` 立即返回后台 job 句柄。                                                                                                                                                                                            |
| `process`    | 管理后台任务：`action` 取 `list` / `status` / `kill`。                                                                                                                                                                                                                  |

## 图片读取

`media_read` 读到图片文件（png / jpeg / gif / webp / bmp）时按 magic bytes 嗅探（animated png 与 jpeg 的 0xF7 标记视为非图片报错），处理管线与 pi 对齐：bmp 转成 png，EXIF orientation 先应用转正；已经在 2000×2000 内且 base64 小于 4.5 MiB 的图片原样发送，否则按比例用 Lanczos3 缩到 2000×2000 内，再在 PNG 与 JPEG（质量 80/85/70/55/40）候选里选第一个 base64 小于 4.5 MiB 的，尺寸按 ×0.75 递缩到 1×1；仍放不下、原始文件超过 32 MiB、或像素超过 4000 万时报错。然后以一次新的模型请求（user 消息 = 图片 block + query 文本，query 缺省 "Describe this image."）得到文本回答并作为工具结果返回；工具结果永远是 string，不携带 image block。模型选择：config `media_read.image` 专用模型，否则会话模型；所选模型 `input` 不含 image 时报错 string（`model <id> does not accept image input`）。四家 wire 都能在 user 消息里承载 image block：Anthropic 原样传递 canonical image block，Completions 转 data URL 的 image_url part，Responses 转 input_image，Gemini 转 inlineData。`read` 读到图片文件直接报错 `x.png is an image file; use media_read`，普通 binary 仍是原来的 binary-file 错误。

## 后台任务

- 后台 shell job 最多 64 个；每个 job 独立进程组，stdout/stderr 合并到有界捕获，完成后回收。
- `bash` 带 `background: true` 时立即返回 `[job <id> pid <n>]` 句柄，不阻塞；`process` 的 `list` 列出 job，`status` 读取输出尾部（`tail_lines` 默认 50），`kill` 终止整个进程组。

## 长输出

本地工具输出超过 50,000 字节时，会把完整结果保存到数据目录下的文件，并返回中间截断的预览与落盘路径提示。

## 分发

向模型广告的工具面只有 `codemode`（没有 config 开关）：read / write / edit / bash / process / agent 与 MCP wire 名只出现在 system prompt 的 `<codemode>` 段与脚本 `tools.<name>(args)` 可达集中，由 Turn 循环分发。直接调用本地工具执行入口仍可执行（kernel 不做 call-time 门）；所有工具调用直接分发执行（无权限 gate），内建工具的 `before_tool` hook 可否决或改写调用，见 [Hooks](/zh/docs/hooks/)。`agent` 默认后台（OIR-94）：调用立即返回 ack，报告在后续 step 以 `agent_report` 送达；显式 `background: false` 才在本次调用内等待报告，详见 [子 agent](/zh/docs/subagents/)。
