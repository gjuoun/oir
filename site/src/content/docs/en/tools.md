---

title: Built-in tools
description: How read, media_read, write, edit, bash and process behave, and how long output is spilled to disk.
order: 5
section: capabilities
---

# Built-in tools

The model's only top-level declared tool is `codemode`; the local tools read / media_read / write / edit / bash / process, subagents and MCP tools are all called from codemode scripts, described in [codemode](/docs/codemode/), [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) respectively.

## Tool table

| Tool         | Behavior                                                                                                                                                                                                                                                                                                                                                                            |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | Reads text (`start_line`/`end_line` inclusive, out-of-range clamped, inverted auto-swapped; anchor line `<path>#L<a>-<b>[ of <total>]` + right-aligned line numbers; 2000 chars/line and 48,976-char response truncation; refuses >50 MiB, document extensions and binary files) or lists a directory; an image file (png/jpeg/gif/webp/bmp) errors out and points at `media_read`. |
| `media_read` | Looks at an image (png/jpeg/gif/webp/bmp, pi pipeline) and answers a question: one fresh model request (image block + query) returns the model's text answer; query is optional (default "Describe this image."); non-images error out.                                                                                                                                             |
| `write`      | Creates or overwrites a file, creating parent directories automatically.                                                                                                                                                                                                                                                                                                            |
| `edit`       | Replaces exact substrings with an `edits: [{old_string, new_string}, …]` array: each old_string must match once, ranges must not overlap, an empty new_string deletes, and all edits apply atomically.                                                                                                                                                                              |
| `bash`       | Runs a shell inside cwd; returns synchronously, or with `background: true` returns a background job handle immediately.                                                                                                                                                                                                                                                             |
| `process`    | Manages background jobs: `action` is `list` / `status` / `kill`.                                                                                                                                                                                                                                                                                                                    |

## Image reads

`media_read` sniffs image files (png / jpeg / gif / webp / bmp) by magic bytes (animated pngs and the jpeg 0xF7 marker count as non-images and error out), then processes them pi-style: bmp is converted to png and EXIF orientation is applied first; an image already within 2000x2000, with orientation 1 and a base64 body strictly under 4.5 MiB, is sent byte-identical; when orientation is non-1 but it fits the dimension limits, it is preferably re-encoded as PNG to keep the oriented pixels. Otherwise it is Lanczos3-resized into 2000x2000; each round tries PNG and JPEG candidates (qualities 80/85/70/55/40), preferring the smaller of PNG and q80 JPEG before the remaining JPEG qualities, and sends the first one whose base64 body is strictly under 4.5 MiB; if none fits it shrinks x0.75 down to 1x1, and failing that, a raw file over 32 MiB, or more than 40 megapixels is an error. One fresh model request (user message = image block + query text, query defaulting to "Describe this image.") produces the text answer that comes back as the tool result; the result is always a string and never carries an image block. Model choice: the config `media_read.image` dedicated model, else the session model; a model whose `input` lacks image errors with `model <id> does not accept image input`. All four wires carry an image block in a user message: Anthropic passes the canonical image block through, Completions converts it to a data-URL `image_url` part, Responses to `input_image`, Gemini to inlineData. `read` on an image file errors with `x.png is an image file; use media_read`; plain binaries keep the original binary-file error.

## Background jobs

- Background shell jobs are capped at 64; each job has its own process group, stdout/stderr merge into a bounded capture, and the job is reaped when it finishes.
- `bash` with `background: true` returns a `[job <id> pid <n>]` handle immediately without blocking; a blocking call waits at most a fixed 30 s (no config override), and if still running then is moved to a background job (notify=true, process keeps running). `process` `list` lists jobs, `status` reads the output tail (`tail_lines` defaults to 50, max 1000), and `kill` terminates the whole process group; each session keeps a sliding window of the last 10 tool calls, and the poll limit triggers when the window holds 3 consecutive `status`/`list` calls while the session has a running notify background job (`kill` and other tools are not polls; without a running background job it never triggers), see [codemode](/docs/codemode/).

## Long output

When a local tool's output exceeds 50,000 bytes, the full result is saved to a file under the data directory (see [Config location and schema](/docs/config-location/) for the location) and a middle-truncated preview (default head 12 KiB / tail 4 KiB, for `bash` head 4 KiB / tail 12 KiB) is returned with a hint pointing at the spilled file.

## Dispatch

The advertised tool surface is only `codemode` (there is no config switch): read / media_read / write / edit / bash / process / agent and MCP wire names appear only in the system prompt's `<codemode>` section and in the script-accessible set via `tools.<name>(args)`, dispatched by the Turn loop. Calling the local tool execution entry directly still works (the kernel has no call-time gate); all tool calls dispatch directly (no permission gate), and `before_tool` / `after_tool` hooks on built-in tools (read / media_read / write / edit / bash / process) can deny, rewrite or append content; the outer codemode call, `agent` and MCP do not go through these two events, see [Hooks](/docs/hooks/). `agent` runs in the background by default (OIR-94): the call returns an ack at once and the report arrives in a later step as an `agent_report`; pass `background: false` to wait for the report inside the call, see [Subagents](/docs/subagents/).
