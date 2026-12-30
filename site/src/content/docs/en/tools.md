---

title: Built-in tools
description: The local tools read, media_read, write, edit, bash, job_list, job_status, job_kill and the process alias, plus background jobs and long output.
order: 2
section: capabilities
---

# Built-in tools

The model sees only one top-level tool, `codemode`. The local tools below, and the [subagent](/docs/subagents/) and [MCP](/docs/mcp/) tools, are called from codemode scripts as `tools.<name>(args)`. See the [codemode sandbox](/docs/codemode/).

| Tool         | Purpose                                                                                                                             |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------- |
| `read`       | Read a text file (`start_line` / `end_line` select lines, with line numbers) or list a directory. Use `media_read` for image files. |
| `media_read` | Let the model look at an image (png, jpeg, gif, webp, bmp) and answer questions about it.                                           |
| `write`      | Create or overwrite a file, creating parent directories as needed.                                                                  |
| `edit`       | Replace exact text with `edits: [{old_string, new_string}]`. Each `old_string` must match exactly once.                             |
| `bash`       | Run a shell command in the cwd. Add `background: true` to move it to a background job at once.                                      |
| `job_list`   | List this session's jobs.                                                                                                           |
| `job_status` | Show one job's state and output tail.                                                                                               |
| `job_kill`   | Terminate one job.                                                                                                                  |
| `process`    | Alias for the `job_*` tools, routed by `action` (list/status/kill). Prefer `job_*`.                                                 |

## Background jobs

`bash` waits synchronously by default. A command still running at the deadline turns into a background job. With `background: true`, it returns `[job <id> pid <n>]` at once. When a background job finishes, its result arrives in a later step as `<bash-result job-id="…">`. Do not poll; wait for it. The wait deadline, the poll limit, and the `notify: false` rules are in [How it works](/docs/architecture/).

## Long output

When a tool's output exceeds the limit, the full output is saved under `tool-output/<session>/` in the config directory, and the tool returns a head/tail preview and the file path. To read the rest, page through the file with `read` or search it with `bash`. The truncation rules are in [How it works](/docs/architecture/).
