mod suite {
    use serde_json::{Value, json};

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, SubagentError, parse_agent_request, prompt_description, prompt_schema,
        spawn_payload,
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

    #[test]
    fn subagent_prompt_schema_has_name_and_validates_name() {
        let templates = vec![
            crate::kernel::subagent::parse_template(
                "finder",
                "---\ndescription: finds things\n---\nFINDER BODY\n",
            )
            .unwrap(),
        ];
        let schema = prompt_schema(&templates);
        let prop = &schema["properties"]["name"];
        assert_eq!(prop["type"], "string");
        assert_eq!(prop["pattern"], "^[A-Za-z0-9._-]{1,64}$");
        assert!(
            prop["description"].as_str().unwrap().contains("new job"),
            "{prop}"
        );
        let req = parse_agent_request(
            &json!({"task": "t", "preset": "finder", "name": "w1-qa"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.name.as_deref(), Some("w1-qa"));
        for bad in ["a b", "a/b"] {
            let err = parse_agent_request(
                &json!({"task": "t", "preset": "finder", "name": bad}),
                &templates,
            )
            .unwrap_err();
            assert!(matches!(err, SubagentError::InvalidName(_)), "{bad}: {err}");
        }
        let too_long = "a".repeat(65);
        let err = parse_agent_request(
            &json!({"task": "t", "preset": "finder", "name": too_long}),
            &templates,
        )
        .unwrap_err();
        assert!(matches!(err, SubagentError::InvalidName(_)), "{err}");
        // With job_id the name is ignored (continue keeps the stored name).
        let req = parse_agent_request(
            &json!({"task": "t", "job_id": "s_1", "name": "other"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.name, None);
    }
}
