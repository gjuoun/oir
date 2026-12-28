---

title: Built-in tools
description: The six local tools read, media_read, write, edit, bash and process, plus background jobs and long output.
order: 2
section: capabilities
---

# Built-in tools

The model only sees one top-level tool, `codemode`: the local tools below (and [Subagents](/docs/subagents/) and [MCP](/docs/mcp/) tools) are called from a codemode script with `tools.<name>(args)`, see [codemode sandbox](/docs/codemode/). In [Host mode](/docs/host/), file and shell work uses the external harness's native tools, and oir exposes only the six delegation tools over MCP (no shell or process tools).

| Tool         | What it does                                                                                                                                   |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | Read a text file (`start_line` / `end_line` select lines, numbered) or list a directory; image files point you to `media_read`.                |
| `media_read` | Let the model look at an image (png / jpeg / gif / webp / bmp) and answer a question about it; oversized images are scaled down automatically. |
| `write`      | Create or overwrite a file, creating parent directories.                                                                                       |
| `edit`       | Exact text replacement via `edits: [{old_string, new_string}]`; each `old_string` must match exactly once, all or nothing.                     |
| `bash`       | Run a shell command in cwd; `background: true` returns a background job immediately.                                                           |
| `process`    | Inspect or manage background jobs: `list` / `status` / `kill`.                                                                                 |

## Background jobs

`bash` waits synchronously by default, for up to 30 seconds (5 seconds for known-long commands such as `cargo test/build/check/clippy` and `scripts/check.sh`); if the command is still running after that it turns into a background job and keeps going. `background: true` returns `[job <id> pid <n>]` immediately.

When a background job finishes, its result arrives in a later step as `<bash-result job-id="…">` — so **do not poll**, just wait for it. Use `process` only to read output, list jobs or kill a job: `status` reads the tail of the output and `kill` terminates the whole process group. A job started with `notify: false` does not wake the session when it finishes, which suits servers and watchers.

## Long output

When a `read`, `bash`, `process`, `codemode`, or MCP result exceeds 50,000 bytes, the full output is saved under `tool-output/<session>/` in the config directory and the tool returns a head/tail preview plus the file path (4 KiB head / 12 KiB tail for shell tools; 12 KiB head / 4 KiB tail for file, codemode, and MCP results); page through it with `read` or search it with `bash`. `write` / `edit` only return a receipt and are never capped.
