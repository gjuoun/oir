---

title: Built-in tools
description: How read, write, edit, bash and process behave, and how long output is spilled to disk.
order: 5
section: capabilities
---

# Built-in tools

The model's only top-level declared tool is `codemode`; the local tools read / write / edit / bash / process, subagents and MCP tools are all called from codemode scripts, described in [codemode](/docs/codemode/), [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) respectively.

## Tool table

| Tool      | Behavior                                                                                                                                                                                |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`    | Reads text (supports offset/limit), lists a directory, or views an image (png/jpeg/gif/webp/bmp, auto-processed to 2000x2000 with base64 under 4.5 MiB, sent to the model as an image). |
| `write`   | Creates or overwrites a file, creating parent directories automatically.                                                                                                                |
| `edit`    | Replaces text exactly, requiring a unique match by default (optional `replace_all`).                                                                                                    |
| `bash`    | Runs a shell inside cwd; returns synchronously, or with `background: true` returns a background job handle immediately.                                                                 |
| `process` | Manages background jobs: `action` is `list` / `status` / `kill`.                                                                                                                        |

## Image reads

When `read` hits an image file (png / jpeg / gif / webp / bmp) it is not rejected as binary: the image is sent to the model as an image block, processed pi-style. Magic-byte sniffing rejects animated pngs and the jpeg 0xF7 marker (they fall back to the binary-file error). bmp is converted to png and EXIF orientation is applied first; an image already within 2000x2000 whose base64 body is under 4.5 MiB is sent byte-identical, otherwise it is Lanczos3-resized into 2000x2000 and the first PNG/JPEG candidate (JPEG qualities 80/85/70/55/40) whose base64 fits under 4.5 MiB is sent, shrinking x0.75 down to 1x1. If nothing fits, the raw file exceeds 32 MiB, or the image has more than 40 megapixels, the result is text-only: `Read image file [<mime>]` plus an omit line, with no image block. The first text line `[image/<format> image <path>, <bytes>, <W>x<H>]` describes the image actually sent; conversions and resizes append hint lines (the conversion note, and original/displayed dimensions with the coordinate scale). Images persist with the tool_result in the session and survive replay; compaction summaries keep text only. All four wires carry tool_result images to the provider: Anthropic inside the tool_result content array, Completions as a data-URL `image_url` part after the tool message, Responses inside the function_call_output parts, Gemini as inlineData after the functionResponse. Inside codemode scripts `tools.read` on an image returns only the text, without base64 data.

## Background jobs

- Background shell jobs are capped at 64; each job has its own process group, stdout/stderr merge into a bounded capture, and the job is reaped when it finishes.
- `bash` with `background: true` returns a `[job <id> pid <n>]` handle immediately without blocking; `process` `list` lists jobs, `status` reads the output tail (`tail_lines` defaults to 50), and `kill` terminates the whole process group.

## Long output

When a local tool's output exceeds 30,000 bytes, the full result is saved to a file under the data directory and a middle-truncated preview is returned with a hint pointing at the spilled file.

## Dispatch

The advertised tool surface is only `codemode` (there is no config switch): read / write / edit / bash / process / agent and MCP wire names appear only in the system prompt's `<codemode>` section and in the script-accessible set via `tools.<name>(args)`, dispatched by the Turn loop. Calling the local tool execution entry directly still works (the kernel has no call-time gate); all tool calls dispatch directly (no permission gate), and a `before_tool` hook can still deny or rewrite builtin calls, see [Hooks](/docs/hooks/). `agent` runs in the background by default (OIR-94): the call returns an ack at once and the report arrives in a later step as an `agent_report`; pass `background: false` to wait for the report inside the call, see [Subagents](/docs/subagents/).
