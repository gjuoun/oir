//! Subagent jobs always run in the background: agent_prompt returns
//! an ack at once and the report arrives as a later <agent-result> message.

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

#[test]
fn config_bind_subagent_default_background_e2e() {
    for (tag, input) in [
        (
            "subagent-default-bg",
            json!({"preset": "worker", "task": "find x"}),
        ),
        (
            "subagent-legacy-bg-field",
            json!({"preset": "worker", "task": "find x", "background": false}),
        ),
    ] {
        let parent_n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server = MockServer::start({
            let parent_n = parent_n.clone();
            let input = input.clone();
            move |_, _, body| {
                if body.contains("<active_agent") {
                    completions_text("CHILD REPORT")
                } else if parent_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    completions_tool_call("call_a", "agent_prompt", &input)
                } else {
                    completions_text("FINAL")
                }
            }
        });
        let tree = TempTree::new(tag);
        tree.write(
            "work/.oir/agents/worker.md",
            "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
        );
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
        assert!(reqs.len() >= 3, "{tag}: parent+child+parent requests");
        // OIR-179: the turn no longer drains at the step boundary;
        // the report lands in a later wake-turn request, so find the
        // parent request actually carrying the report text (the
        // system prompt also mentions <agent-result ...>).
        let later_parent = reqs
            .iter()
            .filter(|r| !r.body.contains("<active_agent"))
            .skip(1)
            .find(|r| message_texts(&r.body).contains("CHILD REPORT"))
            .expect("parent request carrying the rendered report");
        let tool_result = last_tool_content(&later_parent.body);
        let parent2 = message_texts(&later_parent.body);
        assert!(
            tool_result.contains("Started background subagent job"),
            "{tag}: ack is the tool result: {tool_result}"
        );
        assert!(
            !tool_result.contains("CHILD REPORT"),
            "{tag}: ack must not carry the report: {tool_result}"
        );
        assert!(
            parent2.contains("<agent-result job-id=\""),
            "{tag}: report rendered as a later message: {parent2}"
        );
        assert!(
            parent2.contains("CHILD REPORT"),
            "{tag}: report reaches the next parent request: {parent2}"
        );
        assert_ok_result(&out);
    }
}
