//! Subagent jobs always run in the background: agent_prompt returns
//! an ack at once and the report arrives as a later <agent-result> message.
use super::mock::{
    TempTree, assert_ok_result, delegate_run, is_child, last_tool_content, message_texts,
    write_worker,
};
use serde_json::json;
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
        let tree = TempTree::new(tag);
        write_worker(&tree);
        let (out, reqs) = delegate_run(&tree, "CHILD REPORT", "call_a", input, "FINAL", "delegate");
        let mut __g0 = reqs.iter().filter(|r| !is_child(r)).skip(1);
        let __g1 = __g0.find(|r| message_texts(&r.body).contains("CHILD REPORT"));
        let later_parent = __g1.expect("parent request carrying the rendered report");
        let tool_result = last_tool_content(&later_parent.body);
        let parent2 = message_texts(&later_parent.body);
        let __a = tool_result.contains("Started background subagent job");
        assert!(__a, "{tag}: ack is the tool result: {tool_result}");
        let __a = !tool_result.contains("CHILD REPORT");
        assert!(__a, "{tag}: ack must not carry the report: {tool_result}");
        let __a = parent2.contains("<agent-result job-id=\"");
        assert!(__a, "{tag}: report rendered as a later message: {parent2}");
        assert!(
            parent2.contains("CHILD REPORT"),
            "{tag}: report reaches the next parent request: {parent2}"
        );
        assert_ok_result(&out);
    }
}
