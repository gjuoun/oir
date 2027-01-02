//! Curated edge-case parity tests against the verbatim JS lookup oracle.

use super::tests::tool_def;
use super::tool_oracle_tests::comparison_suite;
use super::tool_spec::ToolSpecTable;
use serde_json::json;

#[test]
fn curated_lookup_and_short_description_match_js_oracle() {
    let ws = "\u{FEFF}\u{00A0}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\t\r\n";
    let descriptions: [&str; 22] = [
        "",
        "   \t\n \r",
        ws,
        "\u{FEFF}BOM lead  double\n\nline, after dot. Next sentence.",
        "\u{85}NEL is not JS whitespace.\u{85} Keep it.",
        "Do cool thing (opt one);and then do more, extra",
        "Alpha lead (beta) Gamma ( ) inner: text",
        "A start: middle space. B after period; tail",
        "Ends with exclaim! First period. More",
        "No terminal punctuation",
        "Already questioned? Sure.",
        "Already exclaimed! Sure.",
        "Paren close with open (inner)   so slice ( outer )",
        "Only close )",
        " (just space)",
        ". leads dot",
        ": leads colon spaced",
        ":no space after colon should not cut",
        "; with semicolon;next without ws after paren? no (x);cut",
        "中文 描述 测试🚀🚀 emoji 句子。 下一句。",
        "NaN undefined null truthy trailing",
        "„cíl“ Đặc biệt: iki nokta. Sonra",
    ];
    let mut descs: Vec<String> = descriptions.iter().map(|s| (*s).to_owned()).collect();
    for d in &descriptions {
        for pre in ["", " ", ws, "\u{85}"] {
            for post in ["", " ", ws, "\u{85}"] {
                descs.push(format!("{pre}{d}{post}"));
            }
        }
    }

    let mut defs = vec![
        tool_def("codemode", "Never listed tool.", json!({})),
        tool_def(
            "read",
            descriptions[3],
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        tool_def("write", descriptions[2], json!({})),
        tool_def("write", descriptions[1], json!({})),
        tool_def(
            "mcp__slim__tools_search",
            "Search slim tools catalog by keyword",
            json!({}),
        ),
        tool_def(
            "mcp__slim__tools_get",
            "Fetch a slim tool schema declaration",
            json!({}),
        ),
        tool_def("mcp__slim__call", "Invoke a slim server tool", json!({})),
        tool_def(
            "mcp__slim",
            "Server root entry matching exact mcp query",
            json!({}),
        ),
        tool_def(
            "mcp__other__run",
            "Run a tool on another MCP server",
            json!({}),
        ),
        tool_def("job_status", descriptions[19], json!({})),
        tool_def("alpha\u{10000}", "Astral tie candidate", json!({})),
        tool_def("beta\u{E123}", "BMP private tie candidate", json!({})),
    ];
    for (i, name) in ["\u{10000}", "\u{10001}", "\u{E000}A", "\u{E001}A", "zzzz"]
        .iter()
        .enumerate()
    {
        defs.push(tool_def(
            *name,
            descriptions[(i + 6) % descriptions.len()],
            json!({"type": "object"}),
        ));
    }
    for (i, d) in descriptions.iter().enumerate().take(14) {
        defs.push(tool_def(format!("desc_holder_{i:02}"), *d, json!({})));
    }
    let mut table = ToolSpecTable::from_defs(&defs);

    // Empty signature overrides exercise the `/** shortDesc */ ...` fallback branch.
    let mut overrode = 0;
    for entry in &mut table.entries {
        if (entry.name == "write" && overrode < 3)
            || (entry.name.starts_with("desc_holder_") && overrode < 10)
        {
            entry.signature.clear();
            overrode += 1;
        }
    }
    assert!(overrode >= 5);
    assert!(table.entries.iter().any(|t| !t.signature.is_empty()));

    let mut gets: Vec<Vec<String>> = vec![
        vec![],
        vec!["read".into()],
        vec!["read".into(), "write".into()],
        vec![
            "read".into(),
            "missing".into(),
            "mcp__slim__call".into(),
            "unknown".into(),
        ],
        vec!["write".into()],
        vec!["mcp__slim__tools_search".into(), "mcp__slim__call".into()],
        vec!["codemode".into()],
        vec![String::new()],
        vec!["reed".into(), "re".into(), "w".into(), "🚀".into()],
        vec![
            "reed".into(),
            "reed".into(),
            "r🔥d".into(),
            "zz".into(),
            "q".into(),
        ],
        vec![
            "🗂️".into(),
            "🚀".into(),
            "🚀🚀".into(),
            "α".into(),
            "Σ".into(),
        ],
        vec!["\u{85}".into(), ws.to_owned(), "\u{FEFF}".into()],
        vec![
            "a".into(),
            "ab".into(),
            "abc".into(),
            "abcd".into(),
            "z".into(),
        ],
        vec![
            "mcp__slim".into(),
            "mcp__slim__".into(),
            "mcp__other__".into(),
        ],
        vec![
            "\u{10000}".into(),
            "\u{E000}A".into(),
            "\u{10001}".into(),
            "\u{E001}A".into(),
        ],
        vec![
            "x".into(),
            "y".into(),
            "xx".into(),
            "yy".into(),
            "xy".into(),
        ],
        vec![
            "不存在".into(),
            "工具".into(),
            "read ".into(),
            " read".into(),
        ],
        vec!["zzzzzz".into()],
        vec![
            "aaa".into(),
            "aaaa".into(),
            "\u{10000}".into(),
            "\u{E000}A".into(),
            "b".into(),
        ],
        vec![
            "desc_holder_05".into(),
            "desc_holder_06".into(),
            "desc_holder_07".into(),
        ],
    ];
    for extra in ["write", "mcp__slim__call", "不存在工具名字特别长的一个"] {
        gets.push(vec![extra.into(), extra.into(), "w".into()]);
    }

    let searches: Vec<String> = [
        "",
        " ",
        "\t\n",
        ws,
        "\u{85}",
        "\u{FEFF}\u{00A0}x",
        "x\u{FEFF}",
        "mcp__slim",
        "mcp__slim__",
        "mcp__slim__tools",
        "mcp__slim__tools_search",
        "mcp__slim__tools_search__",
        "MCP__SLIM",
        "mcp__other__",
        "mcp__missing",
        "mcp__",
        "mcp__slim extra",
        "mcp__slim__tools search",
        "read",
        "REAd",
        "Write",
        "write content",
        "content write",
        "file text",
        "text file",
        "file read",
        "read file",
        "slim tools",
        "tools slim",
        "search read write",
        "🚀",
        "🗂️ emoji",
        "不存在 🚀",
        "展示 CROSS",
        ". : ;",
        ".",
        ":",
        ";",
        "( )",
        "!",
        "?",
        "  read\u{00A0}write\u{2028}slim  ",
        "\u{00A0}file\u{00A0}read",
        "a b c d",
        "zzzz",
        "NaN undefined",
        ";\u{85}",
        "最近的工具",
        "File READ",
        "file\u{85}read",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();

    comparison_suite("CURATED", &table, &gets, &searches, &descs);
}
