use super::input_shape;
use super::tests::{run, tool_def};
use super::tool_spec::ToolSpecTable;
use super::{no_tool_calls, unavailable_agent};
use serde_json::json;

fn sample_defs() -> Vec<crate::kernel::llm::ToolDef> {
    vec![
        tool_def(
            "codemode",
            "Run code in a sandbox.",
            json!({"type": "object"}),
        ),
        tool_def(
            "read",
            "Read a text file with line-numbered output. Output is an anchor.",
            json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
        ),
        tool_def(
            "write",
            "Create or overwrite a file with the given content; parent directories are created.",
            json!({"type": "object", "properties": {"path": {"type": "string"}, "content": {"type": "string"}}, "required": ["path", "content"]}),
        ),
        tool_def(
            "mcp__slim__tools_search",
            "Search tools by keyword across names and descriptions. Extra detail here.",
            json!({"type": "object"}),
        ),
        tool_def(
            "mcp__slim__call",
            "Call a slim tool",
            json!({"type": "object"}),
        ),
        tool_def(
            "emoji_tool",
            "\u{FEFF}查找 \u{1F680} 文件\u{FEFF}: clé de test\u{85}(note); fin.",
            json!({"type": "object"}),
        ),
    ]
}

#[test]
fn lookup_table_excludes_codemode_and_preserves_order_and_schemas() {
    let defs = sample_defs();
    let table = ToolSpecTable::from_defs(&defs);
    let names: Vec<&str> = table.entries.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "read",
            "write",
            "mcp__slim__tools_search",
            "mcp__slim__call",
            "emoji_tool"
        ]
    );
    assert!(!table.arg_schemas.contains_key("codemode"));
    assert_eq!(
        table.api_get(&[]),
        "api.get(name): pass one or more tool names"
    );
    let wrapped = input_shape::shape_input(&table.arg_schemas, "read", json!("a.txt"));
    assert_eq!(wrapped, Ok(json!({"path": "a.txt"})));
    let multi = input_shape::shape_input(&table.arg_schemas, "write", json!("x"));
    assert_eq!(
        multi,
        Err("write expects an object like {\"path\": ...}; got string".to_owned())
    );
    let unknown_tool = input_shape::shape_input(&table.arg_schemas, "ghost", json!(5));
    assert_eq!(unknown_tool, Ok(json!(5)));
    assert!(
        table
            .api_search("mcp__slim")
            .starts_with("mcp__slim__tools_search — ")
    );
}

async fn assert_sandbox_lookup_eq(
    expr: &str,
    expected: &str,
    defs: &[crate::kernel::llm::ToolDef],
) {
    let lit = serde_json::to_string(expected).expect("json literal");
    let script = format!("const got = {expr}; return got === {lit};");
    let out = run(&script, defs, no_tool_calls(), unavailable_agent()).await;
    assert_eq!(
        out.content, "<log>true</log>",
        "expr {expr}: {}",
        out.content
    );
}

#[tokio::test]
async fn sandbox_js_wrappers_match_host_table_exactly() {
    let defs = sample_defs();
    let table = ToolSpecTable::from_defs(&defs);
    let get_str = |names: &[&str]| -> String {
        let list: Vec<String> = names.iter().map(|s| (*s).to_owned()).collect();
        table.api_get(&list)
    };
    let cases: Vec<(&str, String)> = vec![
        ("api.get()", table.api_get(&[])),
        ("api.get('read')", get_str(&["read"])),
        ("api.get('read', 'write')", get_str(&["read", "write"])),
        ("api.get('missing')", get_str(&["missing"])),
        ("api.get('reed')", get_str(&["reed"])),
        ("api.get('codemode')", get_str(&["codemode"])),
        ("api.get('🚀')", get_str(&["🚀"])),
        ("api.get('', 'read')", get_str(&["", "read"])),
        (
            "api.get(null, 123, true)",
            get_str(&["null", "123", "true"]),
        ),
        (
            "api.get({ toString() { return 'write'; } })",
            get_str(&["write"]),
        ),
        ("api.search()", table.api_search("")),
        ("api.search('')", table.api_search("")),
        ("api.search(null)", table.api_search("")),
        ("api.search(undefined)", table.api_search("")),
        ("api.search('   \\t\\n  ')", table.api_search("   \t\n  ")),
        (
            "api.search('\\uFEFF\\u00A0')",
            table.api_search("\u{FEFF}\u{00A0}"),
        ),
        ("api.search('\\u0085')", table.api_search("\u{85}")),
        ("api.search(12345)", table.api_search("12345")),
        ("api.search('mcp__slim')", table.api_search("mcp__slim")),
        ("api.search('mcp__slim__')", table.api_search("mcp__slim__")),
        (
            "api.search('mcp__slim__tools_search')",
            table.api_search("mcp__slim__tools_search"),
        ),
        (
            "api.search('mcp__slim__tools')",
            table.api_search("mcp__slim__tools"),
        ),
        ("api.search('REAd')", table.api_search("REAd")),
        (
            "api.search('file read source')",
            table.api_search("file read source"),
        ),
        ("api.search('🚀')", table.api_search("🚀")),
        (
            "api.search('zzz-no-match-at-all')",
            table.api_search("zzz-no-match-at-all"),
        ),
    ];
    for (expr, expected) in &cases {
        assert_sandbox_lookup_eq(expr, expected, &defs).await;
    }

    let frozen_script = concat!(
        "try { api.search = () => 'mutated'; } catch (_) {}",
        "try { api.extra = 1; } catch (_) {}",
        "return Object.isFrozen(api) && typeof api.get === 'function' ",
        "&& api.get('read').length > 0 && !('extra' in api)",
        "&& typeof globalThis.tools.read === 'function';"
    );
    let out = run(frozen_script, &defs, no_tool_calls(), unavailable_agent()).await;
    assert_eq!(
        out.content, "<log>true</log>",
        "freeze check: {}",
        out.content
    );
}
