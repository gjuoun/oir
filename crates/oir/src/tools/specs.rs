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
            description: "Read a text file (returns numbered lines) or list a directory. Use offset/limit (1-based lines) for large text files. For image files use media_read.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "offset": {"type": "integer"},
                    "limit": {"type": "integer"}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "media_read",
            description: "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it: a fresh model request carries the image plus your query and this tool returns the model's text answer. The query is optional (default: describe the image). Images only; other media types are an error.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "query": {"type": "string"}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "write",
            description: "Create or overwrite a file with the given content. Parent directories are created.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "content": {"type": "string"}
                },
                "required": ["path", "content"]
            }),
        },
        ToolSpec {
            name: "edit",
            description: "Replace an exact string in a file. old_string must match exactly once unless replace_all is true. Read the file first.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "old_string": {"type": "string"},
                    "new_string": {"type": "string"},
                    "replace_all": {"type": "boolean"}
                },
                "required": ["path", "old_string", "new_string"]
            }),
        },
        ToolSpec {
            name: "bash",
            description: "Run a shell command in the workspace. Returns combined stdout/stderr and the exit code. Set background: true for servers and watchers: it returns a [job <id> pid <n>] handle at once without blocking; read output with the process tool (action status) and stop it with process kill.",
            schema: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string"},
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
            description: "Manage background bash jobs started with bash background: true. action list shows jobs (id, status, pid, elapsed, command); status shows the tail of a job's output (job_id, tail_lines default 50); kill terminates a job's whole process group (job_id).",
            schema: json!({
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["list", "status", "kill"]},
                    "job_id": {"type": "string"},
                    "tail_lines": {"type": "integer", "description": "status only: number of trailing output lines to return (default 50, max 1000)"}
                },
                "required": ["action"]
            }),
        },
        ToolSpec {
            name: "agent",
            description: "Delegate a self-contained task to a sub-agent (sees only the task; parallel within a turn). Runs in the background by default: the call returns an ack immediately and the report arrives later as a message; pass background: false to wait for its one report in this turn. Use for broad searches or independent work; do small lookups yourself. Parallel writers need disjoint files or isolation \"worktree\".",
            schema: subagent::tool_schema(Subagents::On),
        },
        ToolSpec {
            name: "codemode",
            description: "Run async JavaScript that chains tool calls in one step. The code field is the body of an async function: top-level await and return work, call other tools with tools.<name>(args) (e.g. const out = await tools.read({ path: \"x\" })), and hand results back with text(), console.log or return. ALL_TOOLS lists the callable tools with their descriptions. Defaults: 64 MiB heap, no wall-clock limit; every inner call is dispatched individually. Batch independent tool calls with Promise.all.",
            schema: json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string"}
                },
                "required": ["code"]
            }),
        },
    ]
}
