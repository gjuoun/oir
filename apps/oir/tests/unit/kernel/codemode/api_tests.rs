use super::tests::run;
use super::{no_tool_calls, unavailable_agent};
use serde_json::{Value, json};
#[tokio::test]
async fn api_get_and_search_expose_tool_declarations() {
    let defs = vec![
        super::tests::tool_def(
            "read",
            "Read a text file with line-numbered output, or list a directory. Output is an anchor.",
            json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
        ),
        super::tests::tool_def(
            "write",
            "Create or overwrite a file with the given content; parent directories are created.",
            json!({"type": "object"}),
        ),
        super::tests::tool_def(
            "mcp__echo__echo",
            "Echo a message back",
            json!({"type": "object"}),
        ),
    ];
    let __t14 = &[
        "/** Read a text file",
        "read: (args: {",
        "path: string;",
        "Promise&lt;string&gt;;",
    ];
    let __t12 = &["read: (args: {", "write: (args: object)"];
    let __t13 = "return api.get(\"read\", \"write\");";
    let __t10 = &["unknown tool: reed", "read"];
    let __t11 = "api.get(reed) suggests read";
    let __t8 = &["mcp__echo__echo — Echo a message back."];
    let __t9 = "return api.search(\"mcp__echo\");";
    let __t7 = &["mcp__echo__echo — Echo a message back."];
    let __t3 = "return api.search(\"mcp__echo\").includes(\"read\") + ':' + api.search(\"read\").includes(\"mcp__echo__echo\");";
    let __t4 = "api.search is scoped per query";
    let __t1 = &["unknown tool: nope", "unknown tool: missing"];
    let __t2 = "return api.get(\"nope\", \"missing\");";
    let __t0 = "return api.search(\"zzzz\");";
    let cases: [(&str, &str, &[&str]); 8] = [
        ("api.get(read)", "return api.get(\"read\");", __t14),
        ("api.get(read,write)", __t13, __t12),
        (__t11, "return api.get(\"reed\");", __t10),
        ("api.search(mcp__echo)", __t9, __t8),
        ("api.search(echo)", "return api.search(\"echo\");", __t7),
        (__t4, __t3, &["<log>false:false</log>"]),
        ("api.get unknown tools lists both", __t2, __t1),
        ("api.search no match", __t0, &["no tools match: zzzz"]),
    ];
    for (case, script, needles) in cases {
        let out = run(script, &defs, no_tool_calls(), unavailable_agent()).await;
        assert!(!out.is_error, "{case} {script}: {}", out.content);
        for needle in needles {
            let __a = out.content.contains(needle);
            assert!(__a, "{case} {script} missing {needle:?}: {}", out.content);
        }
    }
}

#[tokio::test]
async fn prelude_no_all_tools_keeps_api() {
    let defs: Vec<crate::kernel::llm::ToolDef> = crate::tools::specs()
        .iter()
        .map(|s| crate::kernel::llm::ToolDef::new(s.name, s.description, s.schema.clone()))
        .collect();
    let script = concat!(
        "const readDoc = api.get(\"read\");",
        "const procDoc = api.get(\"process\");",
        "return JSON.stringify({",
        "all_tools: typeof ALL_TOOLS,",
        "no_all_tools: typeof ALL_TOOLS === \"undefined\",",
        "get_fn: typeof api.get === \"function\",",
        "search_fn: typeof api.search === \"function\",",
        "read_len: readDoc.length,",
        "read_sig: readDoc.includes(\"read:\"),",
        "bash_found: api.search(\"bash\").includes(\"bash\"),",
        "process_unknown: procDoc.startsWith(\"unknown tool: process\"),",
        "process_doc: procDoc.includes(\"Promise<string>\"),",
        "});"
    );
    let out = run(script, &defs, no_tool_calls(), unavailable_agent()).await;
    assert!(!out.is_error, "{}", out.content);
    let raw = out
        .content
        .trim()
        .strip_prefix("<log>")
        .and_then(|s| s.strip_suffix("</log>"))
        .expect("log-wrapped JSON result");
    let v: Value = serde_json::from_str(raw).expect("json result");
    assert_eq!(v["all_tools"], json!("undefined"), "{v}");
    for key in [
        "no_all_tools",
        "get_fn",
        "search_fn",
        "read_sig",
        "bash_found",
        "process_unknown",
    ] {
        assert_eq!(v[key], json!(true), "{key}: {v}");
    }
    assert_eq!(v["process_doc"], json!(false), "{v}");
    assert!(v["read_len"].as_u64().is_some_and(|n| n > 0), "{v}");
}
