use serde_json::json;

use super::*;

fn builtins() -> Vec<ToolDef> {
    crate::tools::specs()
        .into_iter()
        .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
        .collect()
}

#[test]
fn short_description_matches_the_final_prompt_lines() {
    let cases = [
        (
            "Read a text file with line-numbered output, or list a directory. Output is an anchor <path>#L<a>-<b>[ of <total>] then right-aligned <n>:<text> lines.",
            "Read a text file with line-numbered output, or list a directory.",
        ),
        (
            "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it: one fresh model request carries the image.",
            "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it.",
        ),
        (
            "Create or overwrite a file with the given content; parent directories are created.",
            "Create or overwrite a file with the given content; parent directories are created.",
        ),
        (
            "Replace exact substrings in a file. Each old_string must match exactly once.",
            "Replace exact substrings in a file.",
        ),
        (
            "Run a shell command in the workspace; returns combined stdout/stderr and the exit code. A blocking call waits at most a fixed 30 s.",
            "Run a shell command in the workspace; returns combined stdout/stderr and the exit code.",
        ),
        (
            "Manage background bash jobs for long-running tasks. action: list shows jobs.",
            "Manage background bash jobs for long-running tasks.",
        ),
        (
            "Delegate a self-contained task to a subagent job (the job sees only the task; parallel within a turn). Always runs in the background.",
            "Delegate a self-contained task to a subagent job.",
        ),
        (
            "Send instructions to a running or queued subagent job (by job_id from an earlier ack/report): the job sees them at its next step boundary.",
            "Send instructions to a running or queued subagent job.",
        ),
        (
            "Cancel a subagent job's current turn (by job_id from an earlier ack/report); its report status becomes cancelled.",
            "Cancel a subagent job's current turn.",
        ),
        (
            "Delegate a self-contained task to a peer job. The peer template picks the kind.",
            "Delegate a self-contained task to a peer job.",
        ),
        (
            "Steer a running peer job. type oir peers inject the task.",
            "Steer a running peer job.",
        ),
        (
            "Cancel a running peer job's current turn (its session is retained and can be continued with peer_prompt and its job_id). Queued steer messages still run.",
            "Cancel a running peer job's current turn.",
        ),
    ];
    for (full, expected) in cases {
        assert_eq!(short_description(full), expected, "full: {full}");
    }
}

#[test]
fn section_lists_reachable_tools() {
    let mut defs = builtins();
    defs.push(ToolDef::new(
        "mcp__slim__tools_search",
        "Search tools",
        json!({
            "type": "object",
            "properties": {
                "$name": {"type": "string"},
                "query": {"type": "string"}
            },
            "required": ["$name"]
        }),
    ));
    defs.push(ToolDef::new(
        "mcp__slim__call",
        "Call a tool",
        json!({"type": "object"}),
    ));
    let rendered = section(&defs);
    for needle in [
        "<codemode>",
        "</codemode>",
        "- **Tool surface** — codemode is the only declared tool; call every other tool from a codemode script as tools.<name>(args).",
        "- **Batching** — one script per phase: put every independent call known at this step in that script (Promise.all) and chain dependent calls inside it",
        "- **Background jobs** — launch anything that may take more than a few seconds",
        "A job's completion — bash <bash-result job-id=\"…\"> (with exit code and output tail: last 50 lines / ≤6,000 chars), subagent <agent-result job-id=\"…\" name=\"…\" outcome=\"…\">, peer <peer-result job-id=\"…\" name=\"…\" outcome=\"…\"> — arrives as a message with its output and resumes you even if you ended your turn.",
        "never spend a step whose only call is `tools.job_status`",
        "never loop status or sleep",
        "- **Verify narrowly, gate once** — while iterating run only the targeted tests or checks for what you changed",
        "run the repo's full gate (e.g. `bash scripts/check.sh`, or a single stage like `bash scripts/check.sh test`) once at the end",
        "- **Reuse, don't redo** — do not re-read a file you already read or edited this session unless it changed since that read",
        "- **Raw text blocks** — wrap lines between `// __block.<name>` and `// __end__`",
        "- **Tool lookup** — tools are listed below by name and a one-line description. In a script, `api.get(\"name\")` returns the tool's full declaration (jsdoc + signature); `api.search(\"mcp__slim\")` lists the tools under a prefix (namespace) with short descriptions; `api.search(\"query\")` finds tools by keyword. `ALL_TOOLS` lists every callable tool.",
        "- **Tools**",
        "  read — Read a text file with line-numbered output, or list a directory.",
        "  media_read — Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it.",
        "  write — Create or overwrite a file with the given content; parent directories are created.",
        "  edit — Replace exact substrings in a file.",
        "  bash — Run a shell command in the workspace; returns combined stdout/stderr and the exit code.",
        "  job_list — List this session's jobs",
        "  job_status — Inspect one of this session's jobs by job_id",
        "  job_kill — Kill one of this session's jobs by job_id",
        "  process — `process` is a one-round alias of job_list/job_status/job_kill selected by action (list/status/kill) — prefer the flat job_* tools.",
        "  agent_prompt — Delegate a self-contained task to a subagent job.",
        "  agent_steer — Send instructions to a running or queued subagent job.",
        "  agent_kill — Cancel a subagent job's current turn.",
        "- **MCP Servers** — call their tools as mcp__<server>__<tool>; api.search(\"mcp__<server>\") lists a server's tools with short descriptions.",
        "  mcp__slim",
        "- **Examples**",
        "const [a, b] = await Promise.all([tools.read({ path: \"x\" }), tools.read({ path: \"y\" })]);",
        "log({ a, b });",
        "await tools.write({ path: \"notes.md\", content: blocks.notes.text });",
    ] {
        assert!(
            rendered.contains(needle),
            "missing {needle:?} in {rendered}"
        );
    }
    assert_eq!(rendered.matches("mcp__slim\n").count(), 1, "{rendered}");
    assert!(
        !rendered.contains("mcp__slim__tools_search —"),
        "{rendered}"
    );
    assert!(!rendered.contains("mcp__slim__call —"), "{rendered}");
    assert_eq!(rendered.matches("```ts").count(), 1, "{rendered}");
    assert!(!rendered.contains("declare const tools:"), "{rendered}");
    assert!(!rendered.contains("- **Tool types**"), "{rendered}");
    assert!(
        !rendered.contains("Signatures omitted for length:"),
        "{rendered}"
    );
    assert!(!rendered.contains("  read: (args:"), "{rendered}");
    assert!(rendered.ends_with("```\n</codemode>"), "{rendered}");
    for banned in [
        "r27",
        "JS strings",
        "- **Waiting**",
        "- **Long commands**",
        "- **Long jobs**",
    ] {
        assert!(!rendered.contains(banned), "banned {banned:?}: {rendered}");
    }
    let forbidden = concat!("all", "Settled");
    assert!(!rendered.contains(forbidden), "{rendered}");
    let tools_at = rendered.find("- **Tools**").expect("tools");
    let servers_at = rendered.find("- **MCP Servers**").expect("servers");
    let examples_at = rendered.find("- **Examples**").expect("examples");
    assert!(
        tools_at < servers_at && servers_at < examples_at,
        "{rendered}"
    );
}

#[test]
fn section_omits_mcp_servers_without_mcp_tools() {
    let rendered = section(&builtins());
    assert!(!rendered.contains("- **MCP Servers**"), "{rendered}");
    assert!(rendered.contains("  read — Read a text file"), "{rendered}");
    assert!(
        !rendered.contains("Signatures omitted for length:"),
        "{rendered}"
    );
}

#[test]
fn codemode_prompt_payload_excludes_codemode_and_carries_signatures() {
    let payload = crate::kernel::codemode::all_tools_json(&builtins());
    assert!(!payload.contains("\"name\":\"codemode\""), "{payload}");
    let list: Vec<serde_json::Value> = serde_json::from_str(&payload).expect("payload json");
    assert_eq!(list.len(), 12, "{payload}");
    let read = list
        .iter()
        .find(|t| t["name"] == "read")
        .expect("read in payload");
    let signature = read["signature"].as_str().expect("read signature");
    assert!(signature.contains("read: (args: {"), "{signature}");
    assert!(signature.contains("Promise<string>;"), "{signature}");
    assert!(signature.contains("Read a text file"), "{signature}");
    assert!(
        list.iter()
            .all(|t| t["signature"].as_str().is_some_and(|s| !s.is_empty())),
        "{payload}"
    );
}

#[test]
fn section_lists_large_catalogs_without_budget() {
    let names: Vec<String> = (0..300).map(|i| format!("tool_{i:03}")).collect();
    let defs: Vec<ToolDef> = names
        .iter()
        .map(|name| {
            let long_param = format!("argument_{}_pad{}", name, "x".repeat(90));
            ToolDef::new(
                name.clone(),
                "synthetic first sentence. second sentence",
                json!({
                    "type": "object",
                    "properties": { long_param: {"type": "string"} },
                    "required": []
                }),
            )
        })
        .collect();
    let rendered = section(&defs);
    assert!(
        !rendered.contains("Signatures omitted for length:"),
        "{rendered}"
    );
    assert!(
        rendered.contains("  tool_000 — synthetic first sentence."),
        "{rendered}"
    );
    assert!(
        rendered.contains("  tool_299 — synthetic first sentence."),
        "{rendered}"
    );
    for name in &names {
        assert!(
            rendered.contains(&format!("  {name} — ")),
            "missing {name} in {rendered}"
        );
    }
    assert_eq!(rendered.matches("```ts").count(), 1, "{rendered}");
}
