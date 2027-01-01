use super::super::render::Renderer;
use super::tool_helpers::{inner, render_interactive, result, tool_call, tool_result};
use serde_json::json;
fn codemode_call() -> crate::client::daemon::proto::Line {
    tool_call("codemode", json!({"code": "..."}))
}
#[test]
fn outer_tool_line_wraps_to_columns_without_braces() {
    let long = tool_call(
        "read",
        json!({"path":
    "very/long/path/that/overflows/terminal/width/file.txt"}),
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
    let __a = joined.contains("very/long/path/that/overflows/terminal/width/file.txt");
    assert!(__a, "full params survive wrapping: {joined}");
    let __a = out.lines().count() > 1;
    assert!(__a, "wrapped over multiple lines: {out:?}");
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
fn tool_line_cases() {
    // (case, lines, expected interactive output)
    let __t5 = vec![
        codemode_call(),
        inner("read", json!({"path": "a.txt"}), false),
        inner("bash", json!({"command": "false"}), true),
        tool_result("codemode", "ok", false),
        result(),
    ];
    let __t6 = "✓ codemode\n✓ read a.txt\n✗ bash false\n";
    let __t3 = vec![
        codemode_call(),
        inner("read", json!({"path": "a.txt"}), false),
        tool_result("codemode", "boom\nsecond line", true),
        result(),
    ];
    let __t4 = "✓ codemode\n✓ read a.txt\n✗ codemode: boom\n";
    let __t1 = vec![
        tool_call("bash", json!({"command": "exit 1"})),
        tool_result("bash", "", true),
        result(),
    ];
    let __t2 = "outer-error-empty-content";
    let __t0 = vec![
        tool_call(
            "read",
            json!({"path": "src/lib.rs", "start_line": 3, "end_line":
    9}),
        ),
        tool_result("read", "ok", false),
        result(),
    ];
    let cases: Vec<(&str, Vec<crate::client::daemon::proto::Line>, &str)> = vec![
        ("inner-check-cross", __t5, __t6),
        ("outer-codemode-error", __t3, __t4),
        (__t2, __t1, "✓ bash exit 1\n✗ bash\n"),
        ("top-level-display", __t0, "✓ read src/lib.rs:3-9\n"),
    ];
    for (case, lines, expected) in cases {
        let (out, _, _) = render_interactive(&lines, 80);
        assert_eq!(out, expected, "{case}: {out:?}");
    }
}
#[test]
fn inner_lines_render_each_known_tool_display() {
    // (tool, input, expected suffix after "✓ ")
    let __t3 = json!({"path": "w.txt", "content": "x"});
    let __t2 = json!({"action": "status", "job_id": "j1"});
    let __t1 = json!({"task": "find\n bug"});
    let __t0 = json!({"job_id": "j1", "task": "stop"});
    let cases: &[(&str, serde_json::Value, &str)] = &[
        ("read", json!({"path": "a.txt"}), "read a.txt"),
        ("media_read", json!({"path": "p.png"}), "media_read p.png"),
        ("write", __t3, "write w.txt"),
        ("edit", json!({"path": "e.rs", "edits": []}), "edit e.rs"),
        ("bash", json!({"command": "echo\n  a   b"}), "bash echo a b"),
        ("process", __t2, "process status j1"),
        ("job_status", json!({"job_id": "j1"}), "job_status j1"),
        (
            "job_kill",
            json!({"job_id":
    "j1"}),
            "job_kill j1",
        ),
        ("agent_prompt", __t1, "agent_prompt find bug"),
        ("agent_steer", __t0, "agent_steer j1 stop"),
        ("agent_kill", json!({"job_id": "j1"}), "agent_kill j1"),
        ("mcp__srv__x", json!({"id": 3}), "mcp__srv__x {\"id\":3}"),
    ];
    let mut lines = vec![codemode_call()];
    let mut expected = vec!["✓ codemode".to_owned()];
    for (name, input, suffix) in cases {
        lines.push(inner(name, input.clone(), false));
        expected.push(format!("✓ {suffix}"));
    }
    lines.push(tool_result("codemode", "ok", false));
    lines.push(result());
    let (out, _, _) = render_interactive(&lines, 80);
    let want: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(out.lines().collect::<Vec<_>>(), want, "{out:?}");
}
#[test]
fn inner_call_wraps_without_indent_in_plain_mode() {
    let command = "echo a-very-long-command-that-wraps";
    let lines = [
        codemode_call(),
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
