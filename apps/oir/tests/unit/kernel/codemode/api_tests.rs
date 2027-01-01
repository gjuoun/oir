use super::tests::run;
use super::{no_tool_calls, unavailable_agent};
use serde_json::json;
#[tokio::test]
async fn api_get_and_search_expose_tool_declarations() {
    let tools_json = json!([
        {"name": "read", "description": "Read a text file with line-numbered output, or list a directory. Output is an anchor.", "input_schema": {"type": "object", "properties": {"path": {"type": "string"}}}, "signature": "  /** Read a text file with line-numbered output, or list a directory. Output is an anchor. */\n  read: (args: {\n    path: string;\n  }) => Promise<string>;"},
        {"name": "write", "description": "Create or overwrite a file with the given content; parent directories are created.", "input_schema": {"type": "object"}, "signature": "  /** Create or overwrite a file */\n  write: (args: object) => Promise<string>;"},
        {"name": "mcp__echo__echo", "description": "Echo a message back", "input_schema": {"type": "object"}, "signature": "  /** Echo a message back */\n  mcp__echo__echo: (args: object) => Promise<string>;"}
    ])
    .to_string();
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
    let __t5 = "return ALL_TOOLS.map(t => typeof t.signature).join(',');";
    let __t6 = "ALL_TOOLS signatures are strings";
    let __t3 = "return api.search(\"mcp__echo\").includes(\"read\") + ':' + api.search(\"read\").includes(\"mcp__echo__echo\");";
    let __t4 = "api.search is scoped per query";
    let __t1 = &["unknown tool: nope", "unknown tool: missing"];
    let __t2 = "return api.get(\"nope\", \"missing\");";
    let __t0 = "return api.search(\"zzzz\");";
    let cases: [(&str, &str, &[&str]); 9] = [
        ("api.get(read)", "return api.get(\"read\");", __t14),
        ("api.get(read,write)", __t13, __t12),
        (__t11, "return api.get(\"reed\");", __t10),
        ("api.search(mcp__echo)", __t9, __t8),
        ("api.search(echo)", "return api.search(\"echo\");", __t7),
        (__t6, __t5, &["string,string,string"]),
        (__t4, __t3, &["<log>false:false</log>"]),
        ("api.get unknown tools lists both", __t2, __t1),
        ("api.search no match", __t0, &["no tools match: zzzz"]),
    ];
    for (case, script, needles) in cases {
        let out = run(script, &tools_json, no_tool_calls(), unavailable_agent()).await;
        assert!(!out.is_error, "{case} {script}: {}", out.content);
        for needle in needles {
            let __a = out.content.contains(needle);
            assert!(__a, "{case} {script} missing {needle:?}: {}", out.content);
        }
    }
}
