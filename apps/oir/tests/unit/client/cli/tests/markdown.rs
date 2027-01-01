use super::super::markdown::Markdown;
use super::strip_ansi;
use super::tool_helpers::{
    inner, render_format, render_interactive, render_interactive_ansi, result, text, tool_call,
};
fn run(text: &str, ansi: bool) -> String {
    let mut md = Markdown::new(ansi);
    let mut out = md.push(text);
    out.push_str(&md.flush());
    out
}
#[test]
fn markdown_plain_cases() {
    // (case, input, expected plain output)
    let __t2 = "• one\n• two\n1. first\n";
    let __t1 = "**bold** and *it* and `code`\n";
    let __t0 = "```rust\nlet **x** = 1;\n```\nafter\n";
    let cases: &[(&str, &str, &str)] = &[
        ("heading-1", "# Title\n", "Title\n"),
        ("heading-2-3", "## Sub\n### Third\n", "Sub\nThird\n"),
        ("lists", "- one\n* two\n1. first\n", __t2),
        ("quote", "> quoted\n", "│ quoted\n"),
        ("link", "[docs](https://x.y)\n", "docs (https://x.y)\n"),
        ("heading-4-literal", "#### four\n", "#### four\n"),
        ("bold-italic-code", __t1, "bold and it and code\n"),
        ("fence-verbatim", __t0, "let **x** = 1;\nafter\n"),
        ("unmatched-bold", "**open\n", "**open\n"),
        ("unmatched-code", "`open\n", "`open\n"),
        ("unmatched-link", "[half](no-close\n", "[half](no-close\n"),
    ];
    for (case, input, expected) in cases {
        assert_eq!(run(input, false), *expected, "{case}");
    }
}
#[test]
fn markdown_ansi_cases() {
    // (case, input, needle the ANSI output must contain)
    let cases: &[(&str, &str, &str)] = &[
        ("heading", "# Hi\n", "\u{1b}[1mHi\u{1b}[0m\n"),
        ("bold", "**b**\n", "\u{1b}[1m"),
        ("italic", "*i*\n", "\u{1b}[3m"),
        ("code", "`c`\n", "\u{1b}[36m"),
        ("link-url-dim", "[t](http://u)\n", "\u{1b}[2mhttp://u"),
        ("fence-code", "```\ncode\n```\n", "\u{1b}[36mcode"),
    ];
    for (case, input, needle) in cases {
        let out = run(input, true);
        if *case == "heading" {
            assert_eq!(out, *needle, "{case}");
        } else {
            assert!(out.contains(needle), "{case}");
        }
    }
    let out = run("# H\n**b** *i* `c` [t](u)\n- item\n> q\n", false);
    assert!(!out.contains('\u{1b}'), "ansi-off-plain: {out:?}");
}
#[test]
fn markdown_buffers_until_newline() {
    let mut md = Markdown::new(false);
    assert_eq!(md.push("**bo"), "");
    assert_eq!(md.push("ld**"), "");
    assert_eq!(md.push(" x\nnext"), "bold x\n");
    assert_eq!(md.flush(), "next");
    assert_eq!(md.flush(), "");
}
#[test]
fn interactive_codemode_line_is_bare() {
    let __a0 = "codemode";
    let cm = tool_call(__a0, serde_json::json!({"code": "await tools.read({})"}));
    let out = render_format(&[cm, result()], "text", Some(20));
    assert_eq!(out, "✓ codemode\n");
}
#[test]
fn interactive_inner_tool_line_wraps_without_dropping() {
    let __a0 = "bash";
    let __a1 = serde_json::json!({"command": "echo a-very-long-command-that-wraps"});
    let inner = inner(__a0, __a1, false);
    let out = render_format(&[inner], "text", Some(24));
    assert!(out.starts_with("✓ bash "), "{out}");
    for line in out.lines() {
        assert!(line.chars().count() <= 22, "{line}");
    }
    let joined: String = out.lines().collect();
    let __a = joined.contains("echo a-very-long-command-that-wraps");
    assert!(__a, "{joined}");
}
#[test]
fn inner_tool_line_only_when_interactive_and_stream_encodes() {
    let inner = inner("read", serde_json::json!({"path": "a.txt"}), false);
    let __a = render_format(std::slice::from_ref(&inner), "text", None);
    assert_eq!(__a, "");
    let streamed = render_format(&[inner], "stream-json", None);
    let __a = streamed.contains("\"type\":\"inner_tool_call\"");
    assert!(__a, "{streamed}");
    assert!(streamed.contains("\"is_error\":false"), "{streamed}");
}
#[test]
fn renderer_renders_markdown_lines_in_interactive() {
    let texts = [text("# Hi\n"), text("**a** b\n")];
    let (out, _, _) = render_interactive(&texts, 80);
    assert_eq!(out, "Hi\na b\n");
    let (out, _, _) = render_interactive_ansi(&[text("# Hi\n")], 80, true);
    assert_eq!(out, "\u{1b}[1mHi\u{1b}[0m\n");
}
#[test]
fn table_basic_cjk_and_alignments() {
    let src = "| Name | Value | Note |\n|:---|:---:|---:|\n| foo | 1 | 中文 |\n| bar | 22 | x |\n";
    let expected = concat!(
        "╭──────┬───────┬──────╮\n",
        "│ Name │ Value │ Note │\n",
        "├──────┼───────┼──────┤\n",
        "│ foo  │   1   │ 中文 │\n",
        "│ bar  │  22   │    x │\n",
        "╰──────┴───────┴──────╯",
    );
    let plain = run(src, false);
    assert_eq!(plain, expected);
    assert!(!plain.contains('\u{1b}'));
    let colored = run(src, true);
    assert!(colored.contains("\u{1b}[1m") && colored.contains("\u{1b}[2m"));
    assert_eq!(strip_ansi(&colored), plain);
}
#[test]
fn table_inline_markdown_escaped_pipe_and_no_outer_pipes() {
    let src = "Col | Link | Esc\n--- | :---: | ---:\n**bold** | [doc](https://x.y) | a \\| b\n`code` | e\u{0301} | ok\n";
    let plain = run(src, false);
    let expected = concat!(
        "╭──────┬───────────────────┬───────╮\n",
        "│ Col  │       Link        │   Esc │\n",
        "├──────┼───────────────────┼───────┤\n",
        "│ bold │ doc (https://x.y) │ a | b │\n",
        "│ code │         e\u{0301}         │    ok │\n",
        "╰──────┴───────────────────┴───────╯",
    );
    assert_eq!(plain, expected);
    let colored = run(src, true);
    assert!(colored.contains("\u{1b}[36mcode\u{1b}[0m"));
    assert_eq!(strip_ansi(&colored), plain);
}
#[test]
fn table_surrounding_blocks_and_fence_passthrough() {
    let mut md = Markdown::new(false);
    assert_eq!(md.push("before\n\n"), "before\n\n");
    assert_eq!(md.push("| A | B |\n|---|---|\n| 1 | 2 |\n"), "");
    let after = md.push("\nafter\n");
    let tbl = "╭───┬───╮\n│ A │ B │\n├───┼───┤\n│ 1 │ 2 │\n╰───┴───╯\n\nafter\n";
    assert_eq!(after, tbl);
    let fenced = "```\n| A | B |\n|---|---|\n| 1 | 2 |\n```\n";
    assert_eq!(run(fenced, false), "| A | B |\n|---|---|\n| 1 | 2 |\n");
}
#[test]
fn table_streaming_chunks_and_unclosed_flush() {
    let full = "| K | V |\n|---|:---:|\n| a | 12 |\n| b | 3";
    let mut md = Markdown::new(false);
    let chunks = [
        "| K ",
        "| V |\n|-",
        "--|:---:|\n",
        "| a | 12 |\n| b ",
        "| 3",
    ];
    assert_eq!(chunks.iter().map(|c| md.push(c)).collect::<String>(), "");
    let flushed = md.flush();
    assert_eq!(flushed, run(full, false));
    assert!(flushed.contains("│ b │ 3  │"), "{flushed}");
    assert_eq!(md.flush(), "");
}
#[test]
fn table_edge_cases_and_wide_rows() {
    let wide = "w".repeat(140);
    assert!(run(&format!("| A | B |\n|---|---|\n| {wide} | x |\n"), false).contains(&wide));
    assert_eq!(run("a | b\nplain\n", false), "a | b\nplain\n");
    let __a = run("| a | b |\n|---|---|---|\n", false);
    assert_eq!(__a, "| a | b |\n|---|---|---|");
    assert_eq!(run("- a | b\n|---|---|\n", false), "• a | b\n|---|---|");
    let hdr = "╭───┬───╮\n│ A │ B │\n╰───┴───╯\n\nnext\n";
    assert_eq!(run("| A | B |\n|---|---|\n\nnext\n", false), hdr);
    let uneven = "╭───┬───╮\n│ A │ B │\n├───┼───┤\n│ 1 │   │\n│ 2 │ 3 │\n╰───┴───╯";
    let __a = run("| A | B |\n|---|---|\n| 1 |\n| 2 | 3 | 4 |\n", false);
    assert_eq!(__a, uneven);
}
