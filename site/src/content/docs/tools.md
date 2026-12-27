---

title: 内建工具
description: read、media_read、write、edit、bash 与 process 的行为，以及长输出落盘。
order: 5
section: capabilities
---

# 内建工具

模型顶层只声明 `codemode` 一个工具；本地工具 read / media_read / write / edit / bash / process、子 agent 与 MCP 工具都通过 codemode 脚本调用，分别见 [codemode](/zh/docs/codemode/)、[子 agent](/zh/docs/subagents/) 与 [MCP](/zh/docs/mcp/)。

## 工具表

| 工具         | 行为                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | 读文本（`start_line`/`end_line` 含尾、`start_line`/`end_line` < 1 clamp 到 1、`end_line` > 总行数 clamp 到总行数、`start_line` > 总行数返回 `<path> (empty)`、倒序自动交换；输出锚行 `<path>#L<a>-<b>[ of <total>]`，单行省略 `-<b>`，配右对齐行号；单行 2000 字符、响应 48,976 UTF-8 字节截断；>50 MiB、document 扩展名、binary 拒绝）或列目录；嗅探到的图片文件（png/jpeg/gif/webp/bmp）报错并指向 `media_read`（animated PNG 与 JPEG `0xF7` 落回 binary 错误）。 |
| `media_read` | 看图片（png/jpeg/gif/webp/bmp，pi 管线处理）并回答问题：发一次新的模型请求（图片 block + query），返回模型文本回答；query 可选（默认 "Describe this image."）；非图片报错。                                                                                                                                                                                                                                                                                         |
| `write`      | 创建或覆盖文件，自动建父目录。                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `edit`       | 按 `edits: [{old_string, new_string}, …]` 数组精确替换文本：每条 old_string 唯一命中、区间互不重叠、空 new_string 删除、全有或全无。                                                                                                                                                                                                                                                                                                                                |
| `bash`       | 在 cwd 内执行 shell；同步返回，或 `background: true` 立即返回后台 job 句柄。                                                                                                                                                                                                                                                                                                                                                                                        |
| `process`    | 管理后台任务：`action` 取 `list` / `status` / `kill`。                                                                                                                                                                                                                                                                                                                                                                                                              |

## 图片读取

`media_read` 读到图片文件（png / jpeg / gif / webp / bmp）时按 magic bytes 嗅探（animated png 与 jpeg 的 0xF7 标记视为非图片报错），处理管线与 pi 对齐：bmp 转成 png，EXIF orientation 先应用转正；已经在 2000×2000 内、orientation 为 1 且 base64 严格小于 4.5 MiB 的图片原样发送；orientation 非 1 但在尺寸内时尽量转成 PNG 保留转正像素。否则用 Lanczos3 缩到 2000×2000 内，每轮在 PNG 与 JPEG（质量 80/85/70/55/40）候选里优先取 PNG 与 q80 JPEG 中较小者，再依次尝试其余 JPEG，取第一个 base64 严格小于 4.5 MiB 的；都不行则尺寸 ×0.75 递缩到 1×1（内置精简解码器不支持 progressive JPEG `SOF2` 与 lossy WebP：仅可在 orientation 为 1 且满足尺寸/体积上限时原样透传，否则无法转正或缩放而报错）；仍放不下、原始文件超过 32 MiB、或像素超过 4000 万时返回通用省略错误（`could not be resized below the inline image size limit.`，BMP 解码失败另有格式错误）。然后以一次新的模型请求（user 消息 = 图片 block + query 文本，query 缺省 "Describe this image."）得到文本回答并作为工具结果返回；工具结果永远是 string，不携带 image block。模型选择：config `media_read.image` 专用模型，否则会话模型；所选模型 `input` 不含 image 时报错 string（`model <id> does not accept image input`）。四家 wire 都能在 user 消息里承载 image block：Anthropic 原样传递 canonical image block，Completions 转 data URL 的 image_url part，Responses 转 input_image，Gemini 转 inlineData。`read` 读到可嗅探图片文件直接报错 `x.png is an image file; use media_read`，普通 binary（以及 animated PNG / JPEG `0xF7`）报 binary-file 错误。

## 后台任务

- 后台 shell job 注册表上限 64 个；每个 job 独立进程组，stdout/stderr 合并到有界捕获；OS 子进程结束后回收，记录保留在注册表供 `status`/`list` 查询，仅在新起 job 超过 64 时按旧到新淘汰已完成记录（全都在跑则报 `too many background jobs (max 64)`）。
- `bash` 带 `background: true` 时立即返回 `[job <id> pid <n>]` 句柄（`notify: true` 默认附带“勿轮询、等 `<bash-result>`”提示，`notify: false` 附带用 `process` 读取输出的提示），不阻塞；阻塞调用最多等固定 30 s（无 config 覆盖；已知长命令 cargo test/build/check/clippy、scripts/check.sh、feature-gate 前台只探 5 s），到点仍在跑会转成后台 job（notify=true，进程继续）。预计超过几秒的命令（build / test / clippy / repo gate / lint / install）直接用 `background: true`；前台 `sleep <n>`（n ≥ 2 s）直接报错 `foreground sleep is not allowed …`（结束 turn 等 `<bash-result>` 唤醒，别用 sleep 等 job）。`process` 的 `list` 列出 job，`status` 读取输出尾部（`tail_lines` 默认 50，最大 1000），`kill` 终止整个进程组；每个 session 保留最近 10 次工具调用的滑动窗口，窗口内出现连续 3 个 `status`/`list` 且本会话有 running 的 `notify: true` 后台任务时触发 poll limit（第 3 次调用仍成功并在批次末尾掐断 turn；同批第 4 次才返回 `poll limit reached …` 错误；`kill` 与其他工具不算 poll；无 running 的 `notify: true` 后台任务时不触发），详见 [codemode](/zh/docs/codemode/)。

## 长输出

工具输出按 per-tool policy 封顶：read / bash / process / codemode / MCP 结果（含 codemode 内 `tools.mcp__*`）超过 50,000 字节时，把完整结果保存到数据目录下的文件（位置见 [配置目录与 Schema](/zh/docs/config-location/)；未设数据目录或会话时回退 `<temp_dir>/oir/tool-output/`，写盘失败回退内存中间截断），返回中间截断的预览（默认头 12 KiB / 尾 4 KiB，`bash`/`process` 为头 4 KiB / 尾 12 KiB）与落盘路径提示；`read` / `codemode` / `mcp__*` 提示用 `read`（`start_line`/`end_line`）或 `bash` grep 渐进读取，`bash` / `process` 提示用 `bash`（`grep`、`sed -n`）检索或收窄命令输出。write / edit 只回执改动，不设上限。

## 分发

向模型广告的工具面只有 `codemode`（没有 config 开关）：read / media_read / write / edit / bash / process / agent_prompt / agent_steer / agent_kill 与 MCP wire 名只出现在 system prompt 的 `<codemode>` 段与脚本 `tools.<name>(args)` 可达集中，由 Turn 循环分发。直接调用本地工具执行入口仍可执行（kernel 不做 call-time 门）；所有工具调用直接分发执行（无权限 gate），内建工具（read / media_read / write / edit / bash / process）的 `before_tool` / `after_tool` hook 可否决、改写或追加内容，codemode 外层、三个 agent 工具与 MCP 不经过这两个事件，见 [Hooks](/zh/docs/hooks/)。subagent job 始终后台运行（OIR-94）：`agent_prompt` 调用立即返回带 job_id 的 ack，报告在后续 step 以 `agent_report` 送达，详见 [子 agent](/zh/docs/subagents/)。
