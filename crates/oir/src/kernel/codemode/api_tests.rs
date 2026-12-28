use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{Limits, execute, no_tool_calls, unavailable_agent};

#[tokio::test]
async fn api_get_and_search_expose_tool_declarations() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let tools_json = json!([
        {
            "name": "read",
            "description": "Read a text file with line-numbered output, or list a directory. Output is an anchor.",
            "input_schema": {"type": "object", "properties": {"path": {"type": "string"}}},
            "signature": "  /** Read a text file with line-numbered output, or list a directory. Output is an anchor. */\n  read: (args: {\n    path: string;\n  }) => Promise<string>;"
        },
        {
            "name": "write",
            "description": "Create or overwrite a file with the given content; parent directories are created.",
            "input_schema": {"type": "object"},
            "signature": "  /** Create or overwrite a file */\n  write: (args: object) => Promise<string>;"
        },
        {
            "name": "mcp__echo__echo",
            "description": "Echo a message back",
            "input_schema": {"type": "object"},
            "signature": "  /** Echo a message back */\n  mcp__echo__echo: (args: object) => Promise<string>;"
        }
    ])
    .to_string();
    let cases: [(&str, &[&str]); 6] = [
        (
            "return api.get(\"read\");",
            &[
                "/** Read a text file",
                "read: (args: {",
                "path: string;",
                "Promise&lt;string&gt;;",
            ],
        ),
        (
            "return api.get(\"read\", \"write\");",
            &["read: (args: {", "write: (args: object)"],
        ),
        ("return api.get(\"reed\");", &["unknown tool: reed", "read"]),
        (
            "return api.search(\"mcp__echo\");",
            &["mcp__echo__echo — Echo a message back."],
        ),
        (
            "return api.search(\"echo\");",
            &["mcp__echo__echo — Echo a message back."],
        ),
        (
            "return ALL_TOOLS.map(t => typeof t.signature).join(',');",
            &["string,string,string"],
        ),
    ];
    for (script, needles) in cases {
        let out = execute(
            script,
            "default",
            &tools_json,
            &limits,
            &cancel,
            no_tool_calls(),
            unavailable_agent(),
        )
        .await;
        assert!(!out.is_error, "{script}: {}", out.content);
        for needle in needles {
            assert!(
                out.content.contains(needle),
                "{script} missing {needle:?}: {}",
                out.content
            );
        }
    }
    let read_only = execute(
        "return api.search(\"mcp__echo\").includes(\"read\") + ':' + api.search(\"read\").includes(\"mcp__echo__echo\");",
        "default",
        &tools_json,
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(
        read_only.content.contains("<log>false:false</log>"),
        "{}",
        read_only.content
    );
    let unknown = execute(
        "return api.get(\"nope\", \"missing\");",
        "default",
        &tools_json,
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(
        unknown.content.contains("unknown tool: nope"),
        "{}",
        unknown.content
    );
    assert!(
        unknown.content.contains("unknown tool: missing"),
        "{}",
        unknown.content
    );
    let none = execute(
        "return api.search(\"zzzz\");",
        "default",
        &tools_json,
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(
        none.content.contains("no tools match: zzzz"),
        "{}",
        none.content
    );
}
