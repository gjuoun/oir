---

title: 内建工具
description: read、write、edit、bash 与 process 的行为，以及长输出落盘。
order: 5
section: capabilities
---

# 内建工具

模型顶层只声明 `codemode` 一个工具；本地工具 read / write / edit / bash / process、子 agent 与 MCP 工具都通过 codemode 脚本调用，分别见 [codemode](/zh/docs/codemode/)、[子 agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/)。

## 工具表

| 工具      | 行为                                                                                                                                     |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `read`    | 读文本（支持 offset/limit）、列目录，或看图片（png/jpeg/gif/webp/bmp，自动处理至 2000×2000、base64 <4.5 MiB，以 image block 发给模型）。 |
| `write`   | 创建或覆盖文件，自动建父目录。                                                                                                           |
| `edit`    | 精确替换文本，默认要求唯一匹配（可选 `replace_all`）。                                                                                   |
| `bash`    | 在 cwd 内执行 shell；同步返回，或 `background: true` 立即返回后台 job 句柄。                                                             |
| `process` | 管理后台任务：`action` 取 `list` / `status` / `kill`。                                                                                   |

## 图片读取

`read` 读到图片文件（png / jpeg / gif / webp / bmp）时不按二进制拒绝，而是把图片以 image block 发给模型，处理管线与 pi 对齐：先按 magic bytes 嗅探，animated png 与 jpeg 的 0xF7 标记会被拒（落回二进制文件错误）；bmp 转成 png，EXIF orientation 先应用转正；已经在 2000×2000 内且 base64 小于 4.5 MiB 的图片原样发送，否则按比例用 Lanczos3 缩到 2000×2000 内，再在 PNG 与 JPEG（质量 80/85/70/55/40）候选里选第一个 base64 小于 4.5 MiB 的，尺寸按 ×0.75 递缩到 1×1；仍放不下、原始文件超过 32 MiB、或像素超过 4000 万时，只回文本 `Read image file [<mime>]` 加一行 omit 说明，不附 image block。文本第一行 `[image/<格式> image <路径>, <字节数>, <宽>x<高>]` 描述的是实际发出的图片，格式转换与发生缩放时后面追加 hint 行（转换说明、原图/显示尺寸与坐标换算倍数）。图片随 tool_result 存进会话、重放不丢；压缩摘要只保留文本。四家 wire 都会把 tool_result 的图片带给 provider：Anthropic 放在 tool_result content 数组，Completions 以 data URL 的 image_url part 跟在 tool 消息后，Responses 放进 function_call_output 的 parts，Gemini 以 inlineData 跟在 functionResponse 后。codemode 脚本里的 `tools.read` 读图只返回文本，不暴露 base64 数据。

## 后台任务

- 后台 shell job 最多 64 个；每个 job 独立进程组，stdout/stderr 合并到有界捕获，完成后回收。
- `bash` 带 `background: true` 时立即返回 `[job <id> pid <n>]` 句柄，不阻塞；`process` 的 `list` 列出 job，`status` 读取输出尾部（`tail_lines` 默认 50），`kill` 终止整个进程组。

## 长输出

本地工具输出超过 30,000 字节时，会把完整结果保存到数据目录下的文件，并返回中间截断的预览与落盘路径提示。

## 分发

向模型广告的工具面只有 `codemode`（没有 config 开关）：read / write / edit / bash / process / agent 与 MCP wire 名只出现在 system prompt 的 `<codemode>` 段与脚本 `tools.<name>(args)` 可达集中，由 Turn 循环分发。直接调用本地工具执行入口仍可执行（kernel 不做 call-time 门）；所有工具调用直接分发执行（无权限 gate），内建工具的 `before_tool` hook 可否决或改写调用，见 [Hooks](/zh/docs/hooks/)。`agent` 默认后台（OIR-94）：调用立即返回 ack，报告在后续 step 以 `agent_report` 送达；显式 `background: false` 才在本次调用内等待报告，详见 [子 agent](/zh/docs/subagents/)。
