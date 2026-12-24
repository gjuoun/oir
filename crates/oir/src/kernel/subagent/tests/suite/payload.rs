mod suite {
    use serde_json::{Value, json};

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, report_payload, spawn_payload, tool_description, tool_schema,
    };

    #[test]
    fn subagent_payload_shapes() {
        let spawn: Value = serde_json::from_str(&spawn_payload(
            "call_1",
            "s_child",
            "general",
            "do thing",
            Context::Fork,
            true,
            "/wt",
            "m1",
        ))
        .unwrap();
        assert_eq!(spawn["call_id"], "call_1");
        assert_eq!(spawn["child"], "s_child");
        assert_eq!(spawn["agent"], "general");
        assert_eq!(spawn["description"], "do thing");
        assert_eq!(spawn["context"], "fork");
        assert_eq!(spawn["background"], true);
        assert_eq!(spawn["worktree"], "/wt");
        assert_eq!(spawn["model"], "m1");
        let report: Value = serde_json::from_str(&report_payload(
            "s_child",
            "explore",
            "search",
            "stop",
            "found it",
            "foot",
            &json!({"input_tokens": 3}),
        ))
        .unwrap();
        assert_eq!(report["agent_id"], "s_child");
        assert_eq!(report["agent"], "explore");
        assert_eq!(report["status"], "stop");
        assert_eq!(report["report"], "found it");
        assert_eq!(report["footer"], "foot");
        assert_eq!(report["usage"]["input_tokens"], 3);
        let schema = tool_schema(Subagents::On);
        assert_eq!(schema["required"], json!(["task"]));
        assert_eq!(
            schema["properties"]["type"]["enum"],
            json!(["general", "explore"])
        );
        assert!(tool_description(Subagents::Explicit).contains("explicitly asks"));
        assert!(tool_description(Subagents::On).contains("\nTypes:"));
        assert!(tool_description(Subagents::On).contains("- explore:"));
    }
}
