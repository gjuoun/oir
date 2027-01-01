use super::tool_helpers::{inner, render_interactive, result, text, tool_call, tool_result};
use crate::client::daemon::proto::Line;
use serde_json::json;
#[test]
fn tool_block_render_cases() {
    // (case, lines, expected output)
    let __t6 = vec![
        text("hi\n"),
        tool_call("ls", json!({})),
        text("bye\n"),
        result(),
    ];
    let __t7 = "text-streams-around-tools";
    let __t4 = vec![
        tool_call("read", json!({"path": "one.txt"})),
        tool_result("read", "ok", false),
        tool_call("read", json!({"path": "two.txt"})),
        tool_result("read", "ok", false),
        result(),
    ];
    let __t5 = "✓ read one.txt\n\n✓ read two.txt\n";
    let __t2 = vec![
        text("before\n"),
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        tool_result("codemode", "ok", false),
        text("after\n"),
        result(),
    ];
    let __t3 = "before\n\n✓ codemode\n✓ read a.txt\n\nafter\n";
    let __t0 = vec![
        tool_call("read", json!({"path": "a.txt"})),
        tool_result("read", "ok", false),
        result(),
        text("next\n"),
        result(),
    ];
    let __t1 = "turn-reset-no-leading-blank";
    let cases: Vec<(&str, Vec<Line>, &str)> = vec![
        (__t7, __t6, "hi\n\n✓ ls {}\n\nbye\n"),
        ("blank-between-blocks", __t4, __t5),
        ("text-and-tool-separation", __t2, __t3),
        (__t1, __t0, "✓ read a.txt\nnext\n"),
    ];
    for (case, lines, expected) in cases {
        let (out, _, _) = render_interactive(&lines, 80);
        assert_eq!(out, expected, "{case}: {out:?}");
    }
    // The text-around-tools case also pins the exit code.
    let lines = [
        text("hi\n"),
        tool_call("ls", json!({})),
        text("bye\n"),
        result(),
    ];
    let (_, _, exit) = render_interactive(&lines, 80);
    assert_eq!(exit, 0, "text-streams-around-tools exit");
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
