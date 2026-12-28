mod suite {
    use serde_json::{Value, json};

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, prompt_description, prompt_schema, report_payload, spawn_payload,
    };

    #[test]
    fn subagent_payload_shapes() {
        let spawn: Value = serde_json::from_str(&spawn_payload(
            "call_1",
            "s_job",
            "worker",
            "do thing",
            Context::Fork,
            "m1",
        ))
        .unwrap();
        assert_eq!(spawn["call_id"], "call_1");
        assert_eq!(spawn["job_id"], "s_job");
        assert_eq!(spawn["preset"], "worker");
        assert_eq!(spawn["description"], "do thing");
        assert_eq!(spawn["context"], "fork");
        assert!(spawn.get("background").is_none(), "{spawn}");
        assert_eq!(spawn["model"], "m1");
        let report: Value = serde_json::from_str(&report_payload(
            "s_job",
            "worker",
            "search",
            "stop",
            "found it",
            "foot",
            "/tmp/oir/agent-0123abcd-report.md",
            &json!({"input_tokens": 3}),
        ))
        .unwrap();
        assert_eq!(report["job_id"], "s_job");
        assert_eq!(report["preset"], "worker");
        assert_eq!(report["description"], "search");
        assert_eq!(report["status"], "stop");
        assert_eq!(report["report"], "found it");
        assert_eq!(report["footer"], "foot");
        assert_eq!(report["path"], "/tmp/oir/agent-0123abcd-report.md");
        assert_eq!(report["usage"]["input_tokens"], 3);
        let schema = prompt_schema(&crate::kernel::subagent::default_templates());
        assert_eq!(schema["required"], json!(["task"]));
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        assert!(
            schema["properties"]["preset"]["description"]
                .as_str()
                .is_some_and(
                    |d| d.contains("required for a new job") && !d.contains("default worker")
                ),
            "{schema}"
        );
        assert!(
            prompt_description(
                Subagents::Explicit,
                &crate::kernel::subagent::default_templates()
            )
            .contains("explicitly asks")
        );
        assert!(
            !prompt_description(Subagents::On, &crate::kernel::subagent::default_templates())
                .contains("Types:")
        );
        assert!(
            prompt_description(Subagents::On, &crate::kernel::subagent::default_templates())
                .contains("No presets are available.")
        );
    }
}
