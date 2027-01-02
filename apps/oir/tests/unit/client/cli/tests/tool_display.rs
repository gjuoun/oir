use super::super::tool_display::display;
use serde_json::{Value, json};
/// Assert one display case: `disp!(case, tool, input, expected)`.
macro_rules! disp {
    ($case:expr, $name:expr, $input:expr, $want:expr) => {
        assert_eq!(
            display($name, &$input),
            $want,
            "{} {} {}",
            $case,
            $name,
            $input
        )
    };
}
/// Assert the JSON fallback for a misshapen known-tool input.
macro_rules! fb {
    ($name:expr, $input:expr) => {
        assert_eq!(
            display($name, &$input),
            serde_json::to_string(&$input).expect("json"),
            "fallback {} {}",
            $name,
            $input
        )
    };
}
#[test]
fn tool_display_cases() {
    disp!("read-path", "read", json!({"path": "a.txt"}), "a.txt");
    disp!(
        "read-window",
        "read",
        json!({"path": "a.txt", "start_line": 10, "end_line": 20}),
        "a.txt:10-20"
    );
    disp!(
        "read-start-only",
        "read",
        json!({"path": "a.txt", "start_line": 10}),
        "a.txt:10-"
    );
    disp!(
        "read-end-only",
        "read",
        json!({"path": "a.txt", "end_line": 20}),
        "a.txt:-20"
    );
    disp!(
        "read-1-5",
        "read",
        json!({"path": "a.txt", "start_line": 1, "end_line": 5}),
        "a.txt:1-5"
    );
    disp!(
        "media-read",
        "media_read",
        json!({"path": "img.png", "query": "what?"}),
        "img.png"
    );
    disp!(
        "write",
        "write",
        json!({"path": "out.txt", "content": "hi"}),
        "out.txt"
    );
    disp!(
        "edit",
        "edit",
        json!({"path": "src.rs", "edits": [{"old_string": "a", "new_string": "b"}]}),
        "src.rs"
    );
    disp!(
        "bash",
        "bash",
        json!({"command": "cargo test -p oir"}),
        "cargo test -p oir"
    );
    disp!(
        "bash-collapsed",
        "bash",
        json!({"command": "echo a\n\n  b\t c\n"}),
        "echo a b c"
    );
    disp!("job-list", "job_list", json!({}), "");
    disp!(
        "job-status-extra-fields",
        "job_status",
        json!({"job_id": "j7", "tail_lines": 20, "action": "other"}),
        "j7"
    );
    disp!(
        "job-status",
        "job_status",
        json!({"job_id": "j9", "tail_lines": 5}),
        "j9"
    );
    disp!("job-kill", "job_kill", json!({"job_id": "s_2"}), "s_2");
    disp!(
        "agent-prompt",
        "agent_prompt",
        json!({"task": "find\n  the  bug", "preset": "worker"}),
        "find the bug"
    );
    disp!(
        "agent-steer",
        "agent_steer",
        json!({"job_id": "j1", "task": "stop\n now"}),
        "j1 stop now"
    );
    disp!("agent-kill", "agent_kill", json!({"job_id": "j1"}), "j1");
    disp!(
        "unknown-json",
        "ls",
        json!({"a": 1, "b": "x"}),
        "{\"a\":1,\"b\":\"x\"}"
    );
    disp!("mcp-json", "mcp__srv__do", json!({"id": 3}), "{\"id\":3}");
}
#[test]
fn tool_display_fallback_and_shape() {
    fb!("read", json!({}));
    fb!("read", json!({"path": 5}));
    fb!("media_read", json!({"query": "no path"}));
    fb!("write", json!({"content": "x"}));
    fb!("edit", json!({"path": ""}));
    fb!("bash", json!({"command": 1}));
    fb!("bash", json!({"command": "   "}));
    fb!("job_status", json!({}));
    fb!("job_status", json!({"job_id": 5, "tail_lines": 3}));
    fb!("job_status", json!({"job_id": ""}));
    fb!("agent_prompt", json!({"preset": "worker"}));
    fb!("agent_steer", json!({"job_id": "j1"}));
    fb!("agent_steer", json!({"task": "t"}));
    fb!("agent_kill", json!({}));
    let shaped: &[(&str, Value)] = &[
        ("read", json!({"path": "a.txt"})),
        ("bash", json!({"command": "echo\nhi"})),
        ("job_kill", json!({"job_id": "s_4"})),
        ("agent_prompt", json!({"task": "go\nnow"})),
    ];
    for (name, input) in shaped {
        let out = display(name, input);
        let __a = !out.contains(&['{', '\n'][..]);
        assert!(__a, "shape {name}: {out} from {input}");
    }
}
