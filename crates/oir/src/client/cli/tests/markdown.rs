use super::super::markdown::Markdown;
use super::super::render::Renderer;
use crate::client::daemon::proto::{CostLine, Line, UsageLine};
use crate::kernel::stats::SessionStats;

fn run(text: &str, ansi: bool) -> String {
    let mut md = Markdown::new(ansi);
    let mut out = md.push(text);
    out.push_str(&md.flush());
    out
}

#[test]
fn plain_headings_lists_quote_and_link() {
    assert_eq!(run("# Title\n", false), "Title\n");
    assert_eq!(run("## Sub\n### Third\n", false), "Sub\nThird\n");
    assert_eq!(
        run("- one\n* two\n1. first\n", false),
        "• one\n• two\n1. first\n"
    );
    assert_eq!(run("> quoted\n", false), "│ quoted\n");
    assert_eq!(run("[docs](https://x.y)\n", false), "docs (https://x.y)\n");
    assert_eq!(run("#### four\n", false), "#### four\n");
}

#[test]
fn plain_bold_italic_code_stripped() {
    assert_eq!(
        run("**bold** and *it* and `code`\n", false),
        "bold and it and code\n"
    );
}

#[test]
fn fence_body_verbatim_and_delimiters_dropped() {
    assert_eq!(
        run("```rust\nlet **x** = 1;\n```\nafter\n", false),
        "let **x** = 1;\nafter\n"
    );
}

#[test]
fn buffers_until_newline() {
    let mut md = Markdown::new(false);
    assert_eq!(md.push("**bo"), "");
    assert_eq!(md.push("ld**"), "");
    assert_eq!(md.push(" x\nnext"), "bold x\n");
    assert_eq!(md.flush(), "next");
    assert_eq!(md.flush(), "");
}

#[test]
fn unmatched_delimiters_stay_literal() {
    assert_eq!(run("**open\n", false), "**open\n");
    assert_eq!(run("`open\n", false), "`open\n");
    assert_eq!(run("[half](no-close\n", false), "[half](no-close\n");
}

#[test]
fn ansi_styles_applied_when_enabled() {
    assert_eq!(run("# Hi\n", true), "\u{1b}[1mHi\u{1b}[0m\n");
    assert!(run("**b**\n", true).contains("\u{1b}[1m"));
    assert!(run("*i*\n", true).contains("\u{1b}[3m"));
    assert!(run("`c`\n", true).contains("\u{1b}[36m"));
    assert!(run("[t](http://u)\n", true).contains("\u{1b}[2mhttp://u"));
    assert!(run("```\ncode\n```\n", true).contains("\u{1b}[36mcode"));
}

#[test]
fn ansi_off_is_plain_text_everywhere() {
    let out = run("# H\n**b** *i* `c` [t](u)\n- item\n> q\n", false);
    assert!(!out.contains('\u{1b}'), "{out:?}");
}

fn render_texts(texts: &[&str], ansi: bool) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    {
        let mut r = Renderer::new("text", &mut out, &mut err).interactive(80, ansi);
        for text in texts {
            r.line(&Line::TextDelta {
                session_id: "s1".to_owned(),
                text: (*text).to_owned(),
            })
            .expect("render");
        }
    }
    String::from_utf8(out).expect("utf8")
}

fn md_result() -> Line {
    Line::Result {
        session_id: "s1".to_owned(),
        model: "m".to_owned(),
        model_name: "m".to_owned(),
        stop_reason: Some("stop".to_owned()),
        is_error: false,
        error: None,
        result: String::new(),
        report_path: String::new(),
        steps: 1,
        stats: SessionStats::default(),
        usage: UsageLine::default(),
        cost: CostLine::default(),
    }
}

fn render_lines(lines: &[Line], format: &str, columns: Option<usize>) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    {
        let mut r = Renderer::new(format, &mut out, &mut err);
        if let Some(columns) = columns {
            r = r.interactive(columns, false);
        }
        for line in lines {
            r.line(line).expect("render");
        }
    }
    String::from_utf8(out).expect("utf8")
}

fn inner_tool_call(name: &str, input: serde_json::Value) -> Line {
    Line::InnerToolCall {
        session_id: "s1".to_owned(),
        name: name.to_owned(),
        input,
    }
}

#[test]
fn interactive_codemode_line_is_bare() {
    let cm = Line::ToolCall {
        session_id: "s1".to_owned(),
        id: "c1".to_owned(),
        name: "codemode".to_owned(),
        input: serde_json::json!({"code": "await tools.read({})"}),
    };
    let out = render_lines(&[cm, md_result()], "text", Some(20));
    assert_eq!(out, "✓ codemode\n");
}

#[test]
fn interactive_inner_tool_line_wraps_without_dropping() {
    let inner = inner_tool_call(
        "bash",
        serde_json::json!({"command": "echo a-very-long-command-that-wraps"}),
    );
    let out = render_lines(&[inner], "text", Some(24));
    assert!(out.starts_with("✓ bash {"), "{out}");
    for line in out.lines() {
        assert!(line.chars().count() <= 24, "{line}");
    }
    let joined: String = out
        .lines()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.to_owned()
            } else {
                l[2..].to_owned()
            }
        })
        .collect();
    assert!(
        joined.contains("echo a-very-long-command-that-wraps"),
        "{joined}"
    );
}

#[test]
fn inner_tool_line_only_when_interactive_and_stream_encodes() {
    let inner = inner_tool_call("read", serde_json::json!({"path": "a.txt"}));
    assert_eq!(render_lines(std::slice::from_ref(&inner), "text", None), "");
    let streamed = render_lines(&[inner], "stream-json", None);
    assert!(
        streamed.contains("\"type\":\"inner_tool_call\""),
        "{streamed}"
    );
}

#[test]
fn renderer_renders_markdown_lines_in_interactive() {
    assert_eq!(render_texts(&["# Hi\n", "**a** b\n"], false), "Hi\na b\n");
    assert_eq!(render_texts(&["# Hi\n"], true), "\u{1b}[1mHi\u{1b}[0m\n");
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.next() == Some('[') {
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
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
    assert_eq!(
        run("| a | b |\n|---|---|---|\n", false),
        "| a | b |\n|---|---|---|"
    );
    assert_eq!(run("- a | b\n|---|---|\n", false), "• a | b\n|---|---|");
    let hdr = "╭───┬───╮\n│ A │ B │\n╰───┴───╯\n\nnext\n";
    assert_eq!(run("| A | B |\n|---|---|\n\nnext\n", false), hdr);
    let uneven = "╭───┬───╮\n│ A │ B │\n├───┼───┤\n│ 1 │   │\n│ 2 │ 3 │\n╰───┴───╯";
    assert_eq!(
        run("| A | B |\n|---|---|\n| 1 |\n| 2 | 3 | 4 |\n", false),
        uneven
    );
}
