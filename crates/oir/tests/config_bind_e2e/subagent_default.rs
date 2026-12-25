//! OIR-94: the `agent` tool runs its child in the background by default;
//! only an explicit `background: false` waits for the report inline.

use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, last_json_line,
    last_tool_content, message_texts, run_oir,
};

fn assert_ok_result(out: &super::mock::RunOutcome) {
    let result = last_json_line(&out.stdout);
    assert_eq!(result["is_error"], json!(false), "{result}");
    assert_ne!(result["stop_reason"], json!("error"), "{result}");
}

/// (tag, agent input, background expected). No `background` key means the
/// call is queued: the tool result is the ack and the report is rendered as a
/// later message (`agent_report`); an explicit false runs the child inline
/// and returns its report as the tool result.
#[test]
fn config_bind_subagent_default_background_e2e() {
    for (tag, input, background) in [
        ("subagent-default-bg", json!({"task": "find x"}), true),
        (
            "subagent-explicit-fg",
            json!({"task": "find x", "background": false}),
            false,
        ),
    ] {
        let server = MockServer::start(move |n, _, _| match n {
            1 => completions_tool_call("call_a", "agent", &input),
            2 => completions_text("CHILD REPORT"),
            _ => completions_text("FINAL"),
        });
        let tree = TempTree::new(tag);
        let out = run_oir(
            &tree,
            &tree.work(),
            &server,
            &["-p", "delegate", "--output-format", "json"],
        );
        assert!(
            out.success,
            "{tag}: stdout: {} stderr: {}",
            out.stdout, out.stderr
        );
        let reqs = server.requests();
        assert_eq!(reqs.len(), 3, "{tag}: parent+child+parent requests");
        let tool_result = last_tool_content(&reqs[2].body);
        let parent2 = message_texts(&reqs[2].body);
        if background {
            assert!(
                tool_result.contains("Started background agent"),
                "{tag}: ack is the tool result: {tool_result}"
            );
            assert!(
                !tool_result.contains("CHILD REPORT"),
                "{tag}: ack must not carry the report: {tool_result}"
            );
            assert!(
                parent2.contains("[agent worker"),
                "{tag}: report rendered as a later message: {parent2}"
            );
            assert!(
                parent2.contains("CHILD REPORT"),
                "{tag}: report reaches the next parent request: {parent2}"
            );
        } else {
            assert!(
                tool_result.contains("CHILD REPORT"),
                "{tag}: foreground tool result is the report: {tool_result}"
            );
            assert!(
                !tool_result.contains("Started background agent"),
                "{tag}: {tool_result}"
            );
            assert!(
                !parent2.contains("[agent worker"),
                "{tag}: no agent_report for a foreground child: {parent2}"
            );
        }
        assert_ok_result(&out);
    }
}
