use serde_json::json;

use super::super::tool_display::display;

#[test]
fn read_and_media_read_show_path_and_window() {
    assert_eq!(display("read", &json!({"path": "a.txt"})), "a.txt");
    assert_eq!(
        display(
            "read",
            &json!({"path": "a.txt", "start_line": 10, "end_line": 20})
        ),
        "a.txt:10-20"
    );
    assert_eq!(
        display("read", &json!({"path": "a.txt", "start_line": 10})),
        "a.txt:10-"
    );
    assert_eq!(
        display("read", &json!({"path": "a.txt", "end_line": 20})),
        "a.txt:-20"
    );
    assert_eq!(
        display(
            "read",
            &json!({"path": "a.txt", "start_line": 1, "end_line": 5})
        ),
        "a.txt:1-5"
    );
    assert_eq!(
        display("media_read", &json!({"path": "img.png", "query": "what?"})),
        "img.png"
    );
}

#[test]
fn write_and_edit_show_path() {
    assert_eq!(
        display("write", &json!({"path": "out.txt", "content": "hi"})),
        "out.txt"
    );
    assert_eq!(
        display(
            "edit",
            &json!({"path": "src.rs", "edits": [{"old_string": "a", "new_string": "b"}]})
        ),
        "src.rs"
    );
}

#[test]
fn bash_shows_command_collapsed_to_one_line() {
    assert_eq!(
        display("bash", &json!({"command": "cargo test -p oir"})),
        "cargo test -p oir"
    );
    assert_eq!(
        display("bash", &json!({"command": "echo a\n\n  b\t c\n"})),
        "echo a b c"
    );
}

#[test]
fn process_shows_action_and_optional_job() {
    assert_eq!(display("process", &json!({"action": "list"})), "list");
    assert_eq!(
        display(
            "process",
            &json!({"action": "status", "job_id": "j7", "tail_lines": 20})
        ),
        "status j7"
    );
}

#[test]
fn job_tools_show_job_id() {
    assert_eq!(display("job_list", &json!({})), "");
    assert_eq!(
        display("job_status", &json!({"job_id": "j9", "tail_lines": 5})),
        "j9"
    );
    assert_eq!(display("job_kill", &json!({"job_id": "s_2"})), "s_2");
}

#[test]
fn agent_tools_show_their_params() {
    assert_eq!(
        display(
            "agent_prompt",
            &json!({"task": "find\n  the  bug", "preset": "worker"})
        ),
        "find the bug"
    );
    assert_eq!(
        display(
            "agent_steer",
            &json!({"job_id": "j1", "task": "stop\n now"})
        ),
        "j1 stop now"
    );
    assert_eq!(display("agent_kill", &json!({"job_id": "j1"})), "j1");
}

#[test]
fn unknown_and_mcp_tools_fall_back_to_json() {
    assert_eq!(
        display("ls", &json!({"a": 1, "b": "x"})),
        "{\"a\":1,\"b\":\"x\"}"
    );
    assert_eq!(display("mcp__srv__do", &json!({"id": 3})), "{\"id\":3}");
}

#[test]
fn known_tool_with_missing_or_misshapen_param_falls_back_to_json() {
    let cases: Vec<(&str, serde_json::Value)> = vec![
        ("read", json!({})),
        ("read", json!({"path": 5})),
        ("media_read", json!({"query": "no path"})),
        ("write", json!({"content": "x"})),
        ("edit", json!({"path": ""})),
        ("bash", json!({"command": 1})),
        ("bash", json!({"command": "   "})),
        ("process", json!({})),
        ("agent_prompt", json!({"preset": "worker"})),
        ("agent_steer", json!({"job_id": "j1"})),
        ("agent_steer", json!({"task": "t"})),
        ("agent_kill", json!({})),
    ];
    for (name, input) in cases {
        let expected = serde_json::to_string(&input).expect("json");
        assert_eq!(display(name, &input), expected, "{name} {input}");
    }
}

#[test]
fn known_tool_display_has_no_json_braces_or_newlines() {
    let inputs = [
        ("read", json!({"path": "a.txt"})),
        ("bash", json!({"command": "echo\nhi"})),
        ("process", json!({"action": "list"})),
        ("agent_prompt", json!({"task": "go\nnow"})),
    ];
    for (name, input) in inputs {
        let out = display(name, &input);
        assert!(!out.contains(&['{', '\n'][..]), "{name}: {out}");
    }
}
