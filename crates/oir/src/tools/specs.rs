use std::sync::OnceLock;

use serde_json::json;

use crate::kernel::config::Subagents;
use crate::kernel::subagent;

use super::ToolSpec;

/// The eight built-in tools, in the order they are advertised to the model
/// (the tool list is the front of the cached prefix and must not change
/// mid-session).
pub fn specs() -> Vec<ToolSpec> {
    static CACHE: OnceLock<Vec<ToolSpec>> = OnceLock::new();
    CACHE.get_or_init(build_specs).clone()
}

fn build_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "read",
            description: "Read a text file with line-numbered output, or list a directory. Args: path, start_line (1-based, default 1), end_line (inclusive; omit for EOF; an inverted window is auto-swapped, out-of-range lines clamp to the file). Output is an anchor <path>#L<a>-<b>[ of <total>] then right-aligned <n>:<text> lines; lines over 2000 chars are cut and the response caps at 50,000 chars with a truncation marker. Files over 50 MiB, document extensions (pdf/doc/docx/ppt/pptx/odp/xls/xlsx/ods/odt/rtf/epub) and binary files are refused; images: use media_read.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path to the file or directory (relative to the workspace, or absolute)."},
                    "start_line": {"type": "integer", "description": "1-indexed line to start reading from (default 1)."},
                    "end_line": {"type": "integer", "description": "Inclusive 1-indexed line to stop at; omit to read to end of file. An inverted window is auto-swapped; out-of-range lines clamp to the file."}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "media_read",
            description: "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it: one fresh model request carries the image plus your optional query (default: describe the image) and returns the model's text answer. Images only.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path to the image file (relative to the workspace, or absolute)."},
                    "query": {"type": "string", "description": "What to ask about the image; defaults to describing it."}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "write",
            description: "Create or overwrite a file with the given content; parent directories are created.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path to the file to create or overwrite (relative to the workspace, or absolute)."},
                    "content": {"type": "string", "description": "Full file contents to write."}
                },
                "required": ["path", "content"]
            }),
        },
        ToolSpec {
            name: "edit",
            description: "Replace exact substrings in a file with edits: [{ old_string, new_string }, …]. Each old_string must match exactly once, edits must not overlap, and all apply atomically; read the file first.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path to the file to edit (relative to the workspace, or absolute)."},
                    "edits": {
                        "type": "array",
                        "description": "One or more targeted replacements — always an array; there is no single-pair form.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "old_string": {"type": "string", "description": "Exact text to find; must occur exactly once."},
                                "new_string": {"type": "string", "description": "Replacement text; an empty string deletes the match."}
                            },
                            "required": ["old_string", "new_string"]
                        }
                    }
                },
                "required": ["path", "edits"]
            }),
        },
        ToolSpec {
            name: "bash",
            description: "Run a shell command in the workspace; returns combined stdout/stderr and the exit code. Set background: true for servers and watchers — it returns a [job <id> pid <n>] handle at once (read with process status, stop with process kill).",
            schema: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Shell command to run (executed via `bash -lc`)."},
                    "timeout_ms": {
                        "type": "integer",
                        "description": "ms (default 120000, max 1800000)"
                    },
                    "background": {"type": "boolean", "description": "run in the background and return a [job <id> pid <n>] handle immediately; use process to inspect or kill it"},
                    "write_paths": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "directories outside the workspace the command writes to"
                    }
                },
                "required": ["command"]
            }),
        },
        ToolSpec {
            name: "process",
            description: "Manage background bash jobs. action: list shows jobs (id, status, pid, elapsed, command), status shows the output tail (job_id, tail_lines default 50), kill terminates the job's process group (job_id).",
            schema: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "status", "kill"], "description": "list the session's background jobs, read one job's state and output tail, or kill one job's process group."},
                    "job_id": {"type": "string", "description": "Job id from `bash({ background: true })`. Required for status and kill."},
                    "tail_lines": {"type": "integer", "description": "status only: number of trailing output lines to return (default 50, max 1000)"}
                },
                "required": ["action"]
            }),
        },
        ToolSpec {
            name: "agent",
            description: "Delegate a self-contained task to a sub-agent (sees only the task; parallel within a turn). Runs in the background by default: returns an ack at once and the report arrives later as a message; pass background: false to wait for the report. Use for broad searches or independent work; parallel writers need disjoint files or isolation \"worktree\".",
            schema: subagent::tool_schema(Subagents::On),
        },
        ToolSpec {
            name: "codemode",
            description: "Run async JavaScript that chains tool calls in one step. The code field is the body of an async function: top-level await and return work; call other tools with tools.<name>(args) and hand results back with text(), console.log or return. Batch independent calls with Promise.all. ALL_TOOLS lists the callable tools. Raw text blocks between `// __block.<name>` and `// __end__` are lifted into files and exposed as blocks.<name>.path.",
            schema: json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string", "description": "Async JavaScript body to run in the sandbox; top-level await and return work."}
                },
                "required": ["code"]
            }),
        },
    ]
}
