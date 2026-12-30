use serde_json::json;

use super::tool_helpers::{inner, render_interactive, result, text, tool_call, tool_result};

#[test]
fn interactive_text_streams_around_tool_lines_with_blank_lines() {
    let lines = [
        text("hi\n"),
        tool_call("ls", json!({})),
        text("bye\n"),
        result(),
    ];
    let (out, _, exit) = render_interactive(&lines, 80);
    assert_eq!(out, "hi\n\n✓ ls {}\n\nbye\n", "{out:?}");
    assert_eq!(exit, 0);
}

#[test]
fn blank_line_between_tool_blocks_without_leading_or_trailing_blank() {
    let lines = [
        tool_call("read", json!({"path": "one.txt"})),
        tool_result("read", "ok", false),
        tool_call("read", json!({"path": "two.txt"})),
        tool_result("read", "ok", false),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(out, "✓ read one.txt\n\n✓ read two.txt\n", "{out:?}");
}

#[test]
fn text_and_tool_blocks_separate_by_one_blank_line() {
    let lines = [
        text("before\n"),
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        tool_result("codemode", "ok", false),
        text("after\n"),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(
        out, "before\n\n✓ codemode\n✓ read a.txt\n\nafter\n",
        "{out:?}"
    );
}

#[test]
fn turn_state_resets_so_next_turn_has_no_leading_blank() {
    let lines = [
        tool_call("read", json!({"path": "a.txt"})),
        tool_result("read", "ok", false),
        result(),
        text("next\n"),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(out, "✓ read a.txt\nnext\n", "{out:?}");
}

#[test]
fn error_line_wraps_to_columns_keeping_first_line_only() {
    let long = "x".repeat(60);
    let lines = [
        tool_call("bash", json!({"command": "true"})),
        tool_result("bash", &format!("{long}\nsecond"), true),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 20);
    for line in out.lines() {
        assert!(line.chars().count() <= 20, "{line}");
    }
    assert!(out.contains("\n✗ bash: "), "{out}");
    assert!(!out.contains("second"), "{out}");
    let joined: String = out.lines().skip(1).collect();
    assert!(joined.contains(&long), "{joined}");
}
