use std::sync::OnceLock;

use serde_json::json;

use crate::kernel::config::Subagents;
use crate::kernel::subagent;

use super::ToolSpec;

/// The ten built-in tools, in the order they are advertised to the model
/// (the tool list is the front of the cached prefix and must not change
/// mid-session).
pub fn specs() -> Vec<ToolSpec> {
    spec_refs().to_vec()
}

/// The cached built-in specs by reference: callers that only read (and
/// clone the schemas they keep) avoid cloning every schema up front.
pub fn spec_refs() -> &'static [ToolSpec] {
    static CACHE: OnceLock<Vec<ToolSpec>> = OnceLock::new();
    CACHE.get_or_init(build_specs)
}

fn build_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "read",
            description: "Read a text file with line-numbered output, or list a directory. Output is an anchor <path>#L<a>-<b>[ of <total>] then right-aligned <n>:<text> lines; lines over 2000 chars are cut and the response caps at 50,000 chars with a truncation marker. Files over 50 MiB, document extensions (pdf/doc/docx/ppt/pptx/odp/xls/xlsx/ods/odt/rtf/epub) and binary files are refused; images: use media_read. Reuse an earlier read of the same file while it is unchanged instead of re-reading it; use start_line/end_line to re-read only a changed region.",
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
            description: "Replace exact substrings in a file. Each old_string must match exactly once, edits must not overlap, and all apply atomically; read the file first.",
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
            description: "Run a shell command in the workspace; returns combined stdout/stderr and the exit code. A blocking call waits at most a fixed 30 s (no config override, no per-call timeout); if the command is still running at 30 s (known-long commands — cargo test/build/check/clippy, scripts/check.sh, feature-gate — at 5 s) it is moved to the background and returns a [job <id> pid <n>] handle. Start anything expected to take more than a few seconds (builds, tests, linters, repo gates) with background: true directly — it returns the handle at once; completion or kill arrives as a <bash-result job-id=\"…\"> message on a later step, so DO NOT POLL, and end your turn rather than sleeping to wait (a foreground sleep is rejected). process is only for a one-off status check or kill.",
            schema: json!({
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Shell command to run (executed via `bash -lc`)."},
                    "background": {"type": "boolean", "description": "run in the background and return a [job <id> pid <n>] handle immediately, not bound by the blocking 30 s timeout; completion or kill arrives as a <bash-result job-id=\"…\"> message on a later step — DO NOT POLL"},
                    "notify": {"type": "boolean", "description": "with background only (default true): false makes the job silent — its completion neither wakes nor waits for the session; use it for servers and watchers"},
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
            description: "Manage background bash jobs for long-running tasks. action: list shows jobs (id, status, pid, elapsed, command), status shows the output tail (job_id, tail_lines default 50) — for a running session-owned notify job status returns at once with the output tail plus a still-running DO NOT POLL hint while the job runs (completion arrives as a <bash-result> message) — a lone status call still costs a whole step, so put status last in a script with other work or end the turn and let the wakeup resume you, and treat a still-running result as final for that step (do not re-check the same job next step); kill terminates the job's process group (job_id). DO NOT POLL: do not loop status or sleep: do other work or end your turn; completion also arrives as a <bash-result job-id=\"…\"> with the exit code and output tail. 3 consecutive status/list calls while a notify job runs trip the poll limit (last 10 tool calls tracked; kill and other tools are not polls).",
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
            name: subagent::PROMPT_NAME,
            description: Box::leak(
                subagent::prompt_description(Subagents::On, &subagent::default_templates())
                    .into_boxed_str(),
            ),
            schema: subagent::prompt_schema(&subagent::default_templates()),
        },
        ToolSpec {
            name: subagent::STEER_NAME,
            description: Box::leak(subagent::steer_description().into_boxed_str()),
            schema: subagent::steer_schema(),
        },
        ToolSpec {
            name: subagent::KILL_NAME,
            description: Box::leak(subagent::kill_description().into_boxed_str()),
            schema: subagent::kill_schema(),
        },
        ToolSpec {
            name: "codemode",
            description: "Run async JavaScript that chains tool calls in one step. The code field is the body of an async function: top-level await and return work; call other tools with tools.<name>(args) and show results with log({...}) — one XML tag per key inside a <log> block, arrays repeat <item>. Batch independent calls with Promise.all. A script with exactly one tools.* call wastes a step — batch or chain calls inside the script instead of ending the turn between them. ALL_TOOLS lists the callable tools. Raw text blocks between `// __block.<name>` and `// __end__` are lifted into files and exposed as blocks.<name>.path.",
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
