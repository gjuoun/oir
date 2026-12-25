use std::sync::OnceLock;

use serde_json::json;

use crate::kernel::config::Subagents;
use crate::kernel::subagent;
use crate::kernel::types::ToolClass;

use super::ToolSpec;

/// The seven built-in tools, in the order they are advertised to the model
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
            description: "Read a text file (returns numbered lines), view an image file (png, jpeg, gif, webp, bmp, up to 5 MiB; the image is sent to you directly), or list a directory. Use offset/limit (1-based lines) for large text files.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "offset": {"type": "integer"},
                    "limit": {"type": "integer"}
                },
                "required": ["path"]
            }),
            class: ToolClass::Read,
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
            class: ToolClass::Write,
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
            class: ToolClass::Write,
        },
        ToolSpec {
            name: "bash",
            description: "Run a shell command in the workspace. Returns combined stdout/stderr and the exit code. When the OS sandbox is on (see <env>), writes are limited to the workspace and temp dirs: list any other existing directory the command must write to in write_paths (the call is then reviewed like a write there). Set background: true for servers and watchers: it returns a [job <id> pid <n>] handle at once without blocking; read output with the process tool (action status) and stop it with process kill.",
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
            class: ToolClass::Shell,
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
            class: ToolClass::Shell,
        },
        ToolSpec {
            name: "agent",
            description: "Delegate a self-contained task to a sub-agent (sees only the task, returns one report; parallel within a turn). Use for broad searches or independent work; do small lookups yourself. Parallel writers need disjoint files or isolation \"worktree\". background reports arrive later.\nTypes:\n- general: your tools and permissions (research, a focused fix, a review)\n- explore: read-only codebase search: where is X, how does Y work",
            schema: subagent::tool_schema(Subagents::On),
            class: ToolClass::Meta,
        },
        ToolSpec {
            name: "codemode",
            description: "Run async JavaScript that chains tool calls in one step. The code field is the body of an async function: top-level await and return work, call other tools with tools.<name>(args) (e.g. const out = await tools.read({ path: \"x\" })), and hand results back with text(), console.log or return. ALL_TOOLS lists the callable tools with their descriptions. Defaults: 64 MiB heap, 60 s wall clock; every inner call is permission-gated individually.",
            schema: json!({
                "type": "object",
                "properties": {
                    "code": {"type": "string"}
                },
                "required": ["code"]
            }),
            class: ToolClass::Meta,
        },
        ToolSpec {
            name: "list_mcp_resources",
            description: "List the resources (files, records, docs) that MCP servers expose. Read one with read_mcp_resource.",
            schema: json!({
                "type": "object",
                "properties": {
                    "server": {"type": "string", "description": "one server (default: all)"}
                }
            }),
            class: ToolClass::Meta,
        },
        ToolSpec {
            name: "read_mcp_resource",
            description: "Read a resource from an MCP server by URI (see list_mcp_resources).",
            schema: json!({
                "type": "object",
                "properties": {
                    "server": {"type": "string"},
                    "uri": {"type": "string"}
                },
                "required": ["server", "uri"]
            }),
            class: ToolClass::Meta,
        },
    ]
}
