use super::*;
use serde_json::json;
fn has(hay: &str, needle: &str) {
    assert!(hay.contains(needle));
}
fn lacks(hay: &str, needle: &str) {
    assert!(!hay.contains(needle));
}
fn builtins() -> Vec<ToolDef> {
    crate::tools::specs()
        .into_iter()
        .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
        .collect()
}
#[test]
fn short_description_matches_the_final_prompt_lines() {
    let __t16 = "Read a text file with line-numbered output, or list a directory. Output is an anchor <path>#L<a>-<b>[ of <total>] then right-aligned <n>:<text> lines.";
    let __t17 = "Read a text file with line-numbered output, or list a directory.";
    let __t14 = "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it: one fresh model request carries the image.";
    let __t15 = "Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it.";
    let __t12 =
        "Create or overwrite a file with the given content; parent directories are created.";
    let __t13 =
        "Create or overwrite a file with the given content; parent directories are created.";
    let __t11 = "Replace exact substrings in a file. Each old_string must match exactly once.";
    let __t9 = "Run a shell command in the workspace; returns combined stdout/stderr and the exit code. A blocking call waits at most a fixed 30 s.";
    let __t10 =
        "Run a shell command in the workspace; returns combined stdout/stderr and the exit code.";
    let __t7 = "Manage background bash jobs for long-running tasks. action: list shows jobs.";
    let __t8 = "Manage background bash jobs for long-running tasks.";
    let __t6 = "Delegate a self-contained task to a subagent job (the job sees only the task; parallel within a turn). Always runs in the background.";
    let __t4 = "Send instructions to a running or queued subagent job (by job_id from an earlier ack/report): the job sees them at its next step boundary.";
    let __t5 = "Send instructions to a running or queued subagent job.";
    let __t3 = "Cancel a subagent job's current turn (by job_id from an earlier ack/report); its report status becomes cancelled.";
    let __t2 = "Delegate a self-contained task to a peer job. The peer template picks the kind.";
    let __t1 = "Steer a running peer job. type oir peers inject the task.";
    let __t0 = "Cancel a running peer job's current turn (its session is retained and can be continued with peer_prompt and its job_id). Queued steer messages still run.";
    let cases = [
        (__t16, __t17),
        (__t14, __t15),
        (__t13, __t12),
        (__t11, "Replace exact substrings in a file."),
        (__t9, __t10),
        (__t7, __t8),
        (__t6, "Delegate a self-contained task to a subagent job."),
        (__t4, __t5),
        (__t3, "Cancel a subagent job's current turn."),
        (__t2, "Delegate a self-contained task to a peer job."),
        (__t1, "Steer a running peer job."),
        (__t0, "Cancel a running peer job's current turn."),
    ];
    for (full, expected) in cases {
        assert_eq!(short_description(full), expected);
    }
}
#[test]
fn section_lists_reachable_tools() {
    let mut defs = builtins();
    defs.push(ToolDef::new(
        "mcp__slim__tools_search",
        "Search tools",
        json!({
            "type":"object",
            "properties":{"$name":{"type":"string"},"query":{"type":"string"}},
            "required":["$name"]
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
        "- **Tool lookup** — tools are listed below by name and a one-line description. In a script, `api.get(\"name\")` returns the tool's full declaration (jsdoc + signature); `api.search(\"mcp__slim\")` lists the tools under a prefix (namespace) with short descriptions; `api.search(\"query\")` finds tools by keyword.",
        "- **Tools**",
        "  read — Read a text file with line-numbered output, or list a directory.",
        "  media_read — Look at an image file (png, jpeg, gif, webp, bmp) and answer a question about it.",
        "  write — Create or overwrite a file with the given content; parent directories are created.",
        "  edit — Replace exact substrings in a file.",
        "  bash — Run a shell command in the workspace; returns combined stdout/stderr and the exit code.",
        "  job_list — List this session's jobs",
        "  job_status — Inspect one of this session's jobs by job_id",
        "  job_kill — Kill one of this session's jobs by job_id",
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
        assert!(rendered.contains(needle));
    }
    let listed_names: Vec<&str> = rendered
        .lines()
        .filter(|l| l.starts_with("  ") && l.contains(" — "))
        .map(|l| l.trim_start().split(" — ").next().unwrap_or(""))
        .collect();
    let builtin_defs = builtins();
    let expected_names: Vec<&str> = builtin_defs
        .iter()
        .map(|d| d.name.as_str())
        .filter(|n| *n != "codemode")
        .collect();
    assert_eq!(listed_names, expected_names);
    lacks(&rendered, "one-round alias");
    assert_eq!(rendered.matches("mcp__slim\n").count(), 1);
    lacks(&rendered, "mcp__slim__tools_search —");
    lacks(&rendered, "mcp__slim__call —");
    assert_eq!(rendered.matches("```ts").count(), 1);
    lacks(&rendered, "declare const tools:");
    lacks(&rendered, "- **Tool types**");
    lacks(&rendered, "Signatures omitted for length:");
    lacks(&rendered, "  read: (args:");
    assert!(rendered.ends_with("```\n</codemode>"));
    for banned in [
        "r27",
        "JS strings",
        "- **Waiting**",
        "- **Long commands**",
        "- **Long jobs**",
    ] {
        assert!(!rendered.contains(banned));
    }
    let forbidden = concat!("all", "Settled");
    assert!(!rendered.contains(forbidden));
    let tools_at = rendered.find("- **Tools**").expect("tools");
    let servers_at = rendered.find("- **MCP Servers**").expect("servers");
    let examples_at = rendered.find("- **Examples**").expect("examples");
    assert!(tools_at < servers_at && servers_at < examples_at);
}
#[test]
fn section_omits_mcp_servers_without_mcp_tools() {
    let rendered = section(&builtins());
    lacks(&rendered, "- **MCP Servers**");
    has(&rendered, "  read — Read a text file");
    lacks(&rendered, "Signatures omitted for length:");
}
#[test]
fn tool_lookup_table_excludes_codemode_and_carries_signatures() {
    let defs = builtins();
    let table = crate::kernel::codemode::tool_spec::ToolSpecTable::from_defs(&defs);
    assert_eq!(
        table.entries.len(),
        defs.iter().filter(|d| d.name != "codemode").count()
    );
    assert!(
        table
            .entries
            .iter()
            .all(|t| !t.name.is_empty() && t.name != "codemode")
    );
    assert!(table.entries.iter().all(|t| !t.signature.is_empty()));
    assert!(!table.arg_schemas.contains_key("codemode"));
    let read = table
        .entries
        .iter()
        .find(|t| t.name == "read")
        .expect("read");
    has(&read.signature, "read: (args: {");
    has(&read.signature, "Promise<string>;");
    has(&read.signature, "Read a text file");
    assert_eq!(table.api_get(&["read".to_owned()]), read.signature);
    has(&table.api_search("read"), "read — Read a text file");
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
                json!({"type":"object","properties":{long_param:{"type":"string"}},"required":[]}),
            )
        })
        .collect();
    let rendered = section(&defs);
    lacks(&rendered, "Signatures omitted for length:");
    has(&rendered, "  tool_000 — synthetic first sentence.");
    has(&rendered, "  tool_299 — synthetic first sentence.");
    for name in &names {
        assert!(rendered.contains(&format!("  {name} — ")));
    }
    assert_eq!(rendered.matches("```ts").count(), 1);
}
