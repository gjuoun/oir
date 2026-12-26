---

title: Built-in tools
description: How read, write, edit, bash and process behave, and how long output is spilled to disk.
order: 5
section: capabilities
---

# Built-in tools

The model's only top-level declared tool is `codemode`; the local tools read / write / edit / bash / process, subagents and MCP tools are all called from codemode scripts, described in [codemode](/docs/codemode/), [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) respectively.

## Tool table

| Tool         | Behavior                                                                                                                                                                                                                                                                                                                                                                            |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | Reads text (`start_line`/`end_line` inclusive, out-of-range clamped, inverted auto-swapped; anchor line `<path>#L<a>-<b>[ of <total>]` + right-aligned line numbers; 2000 chars/line and 50,000-char response truncation; refuses >50 MiB, document extensions and binary files) or lists a directory; an image file (png/jpeg/gif/webp/bmp) errors out and points at `media_read`. |
| `media_read` | Looks at an image (png/jpeg/gif/webp/bmp, pi pipeline) and answers a question: one fresh model request (image block + query) returns the model's text answer; query is optional (default "Describe this image."); non-images error out.                                                                                                                                             |
| `write`      | Creates or overwrites a file, creating parent directories automatically.                                                                                                                                                                                                                                                                                                            |
| `edit`       | Replaces exact substrings with an `edits: [{old_string, new_string}, …]` array: each old_string must match once, ranges must not overlap, an empty new_string deletes, and all edits apply atomically.                                                                                                                                                                              |
| `bash`       | Runs a shell inside cwd; returns synchronously, or with `background: true` returns a background job handle immediately.                                                                                                                                                                                                                                                             |
| `process`    | Manages background jobs: `action` is `list` / `status` / `kill`.                                                                                                                                                                                                                                                                                                                    |

## Image reads

`media_read` sniffs image files (png / jpeg / gif / webp / bmp) by magic bytes (animated pngs and the jpeg 0xF7 marker count as non-images and error out), then processes them pi-style: bmp is converted to png and EXIF orientation is applied first; an image already within 2000x2000 whose base64 body is under 4.5 MiB is sent byte-identical, otherwise it is Lanczos3-resized into 2000x2000 and the first PNG/JPEG candidate (JPEG qualities 80/85/70/55/40) whose base64 fits under 4.5 MiB is sent, shrinking x0.75 down to 1x1; nothing fitting, a raw file over 32 MiB, or more than 40 megapixels is an error. One fresh model request (user message = image block + query text, query defaulting to "Describe this image.") produces the text answer that comes back as the tool result; the result is always a string and never carries an image block. Model choice: the config `media_read.image` dedicated model, else the session model; a model whose `input` lacks image errors with `model <id> does not accept image input`. All four wires carry an image block in a user message: Anthropic passes the canonical image block through, Completions converts it to a data-URL `image_url` part, Responses to `input_image`, Gemini to inlineData. `read` on an image file errors with `x.png is an image file; use media_read`; plain binaries keep the original binary-file error.

## Background jobs

- Background shell jobs are capped at 64; each job has its own process group, stdout/stderr merge into a bounded capture, and the job is reaped when it finishes.
- `bash` with `background: true` returns a `[job <id> pid <n>]` handle immediately without blocking; `process` `list` lists jobs, `status` reads the output tail (`tail_lines` defaults to 50), and `kill` terminates the whole process group.

## Long output

When a local tool's output exceeds 50,000 bytes, the full result is saved to a file under the data directory and a middle-truncated preview is returned with a hint pointing at the spilled file.

## Dispatch

The advertised tool surface is only `codemode` (there is no config switch): read / write / edit / bash / process / agent and MCP wire names appear only in the system prompt's `<codemode>` section and in the script-accessible set via `tools.<name>(args)`, dispatched by the Turn loop. Calling the local tool execution entry directly still works (the kernel has no call-time gate); all tool calls dispatch directly (no permission gate), and a `before_tool` hook can still deny or rewrite builtin calls, see [Hooks](/docs/hooks/). `agent` runs in the background by default (OIR-94): the call returns an ack at once and the report arrives in a later step as an `agent_report`; pass `background: false` to wait for the report inside the call, see [Subagents](/docs/subagents/).
