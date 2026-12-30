use serde_json::json;

use super::super::render::Renderer;
use super::tool_helpers::{inner, render_interactive, result, tool_call, tool_result};

#[test]
fn outer_tool_line_wraps_to_columns_without_braces() {
    let long = tool_call(
        "read",
        json!({"path": "very/long/path/that/overflows/terminal/width/file.txt"}),
    );
    let (out, err, exit) = render_interactive(&[long, result()], 36);
    assert_eq!(err, "");
    assert_eq!(exit, 0);
    let first = out.lines().next().expect("tool line");
    assert!(first.starts_with("✓ read "), "{out}");
    assert!(!out.contains('{'), "no JSON braces for known tools: {out}");
    for line in out.lines() {
        assert!(line.chars().count() <= 36, "{line}");
    }
    assert!(!out.contains('…'), "nothing truncated away: {out}");
    let joined: String = out.lines().collect();
    assert!(
        joined.contains("very/long/path/that/overflows/terminal/width/file.txt"),
        "full params survive wrapping: {joined}"
    );
    assert!(
        out.lines().count() > 1,
        "wrapped over multiple lines: {out:?}"
    );
}

#[test]
fn unknown_top_level_tool_keeps_json_and_only_in_interactive() {
    let short = tool_call("ls", json!({}));
    let (out, err, exit) = render_interactive(std::slice::from_ref(&short), 80);
    assert_eq!(out, "✓ ls {}\n");
    assert_eq!((err.as_str(), exit), ("", 0));
    let mut bytes: Vec<u8> = Vec::new();
    let mut err_bytes: Vec<u8> = Vec::new();
    let mut r = Renderer::new("text", &mut bytes, &mut err_bytes);
    r.line(&short).expect("render");
    assert_eq!(String::from_utf8(bytes).expect("utf8"), "");
}

#[test]
fn inner_calls_show_check_or_cross_without_indent() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        inner("bash", json!({"command": "false"}), true),
        tool_result("codemode", "ok", false),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(out, "✓ codemode\n✓ read a.txt\n✗ bash false\n", "{out:?}");
}

#[test]
fn outer_codemode_error_appends_error_line_after_inner_calls() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        tool_result("codemode", "boom\nsecond line", true),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(
        out, "✓ codemode\n✓ read a.txt\n✗ codemode: boom\n",
        "{out:?}"
    );
}

#[test]
fn outer_tool_error_with_empty_content_is_name_only() {
    let lines = [
        tool_call("bash", json!({"command": "exit 1"})),
        tool_result("bash", "", true),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(out, "✓ bash exit 1\n✗ bash\n", "{out:?}");
}

#[test]
fn top_level_tool_shows_per_tool_display() {
    let lines = [
        tool_call(
            "read",
            json!({"path": "src/lib.rs", "start_line": 3, "end_line": 9}),
        ),
        tool_result("read", "ok", false),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    assert_eq!(out, "✓ read src/lib.rs:3-9\n", "{out:?}");
}

#[test]
fn inner_lines_render_each_known_tool_display() {
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("read", json!({"path": "a.txt"}), false),
        inner("media_read", json!({"path": "p.png"}), false),
        inner("write", json!({"path": "w.txt", "content": "x"}), false),
        inner("edit", json!({"path": "e.rs", "edits": []}), false),
        inner("bash", json!({"command": "echo\n  a   b"}), false),
        inner(
            "process",
            json!({"action": "status", "job_id": "j1"}),
            false,
        ),
        inner("job_status", json!({"job_id": "j1"}), false),
        inner("job_kill", json!({"job_id": "j1"}), false),
        inner("agent_prompt", json!({"task": "find\n bug"}), false),
        inner(
            "agent_steer",
            json!({"job_id": "j1", "task": "stop"}),
            false,
        ),
        inner("agent_kill", json!({"job_id": "j1"}), false),
        inner("mcp__srv__x", json!({"id": 3}), false),
        tool_result("codemode", "ok", false),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 80);
    let expected = [
        "✓ codemode",
        "✓ read a.txt",
        "✓ media_read p.png",
        "✓ write w.txt",
        "✓ edit e.rs",
        "✓ bash echo a b",
        "✓ process status j1",
        "✓ job_status j1",
        "✓ job_kill j1",
        "✓ agent_prompt find bug",
        "✓ agent_steer j1 stop",
        "✓ agent_kill j1",
        "✓ mcp__srv__x {\"id\":3}",
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), expected, "{out:?}");
}

#[test]
fn inner_call_wraps_without_indent_in_plain_mode() {
    let command = "echo a-very-long-command-that-wraps";
    let lines = [
        tool_call("codemode", json!({"code": "..."})),
        inner("bash", json!({"command": command}), false),
        result(),
    ];
    let (out, _, _) = render_interactive(&lines, 24);
    for line in out.lines() {
        assert!(line.chars().count() <= 22, "{line}");
        assert!(!line.starts_with(' '), "no indent: {line:?}");
    }
    let lines_out: Vec<&str> = out.lines().collect();
    assert!(lines_out[1].starts_with("✓ bash "), "{out}");
    let joined: String = lines_out[1..]
        .iter()
        .map(|l| l.trim_start())
        .collect::<String>();
    assert!(joined.contains(command), "{joined}");
    assert!(!out.contains('{'), "{out}");
}
