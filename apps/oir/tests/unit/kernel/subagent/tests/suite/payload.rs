mod suite {
    use super::super::finder_templates;
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, SubagentError, parse_agent_request, prompt_description, prompt_schema,
        spawn_payload,
    };
    use serde_json::{Value, json};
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
        for (key, expected) in [
            ("call_id", json!("call_1")),
            ("job_id", json!("s_job")),
            ("preset", json!("worker")),
            ("description", json!("do thing")),
            ("context", json!("fork")),
            ("model", json!("m1")),
        ] {
            assert_eq!(spawn[key], expected, "{key}: {spawn}");
        }
        assert!(spawn.get("background").is_none(), "{spawn}");
        let schema = prompt_schema(&crate::kernel::subagent::default_templates());
        assert_eq!(schema["required"], json!(["task"]));
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let preset_desc = schema["properties"]["preset"]["description"]
            .as_str()
            .unwrap();
        assert!(
            preset_desc.contains("required for a new job")
                && !preset_desc.contains("default worker"),
            "{schema}"
        );
        for (mode, needle, present) in [
            (Subagents::Explicit, "explicitly asks", true),
            (Subagents::On, "Types:", false),
            (Subagents::On, "No presets are available.", true),
        ] {
            let desc = prompt_description(mode, &crate::kernel::subagent::default_templates());
            let __a = desc.contains(needle);
            assert_eq!(__a, present, "{mode:?} {needle:?}: {desc}");
        }
        let templates = finder_templates();
        let schema = prompt_schema(&templates);
        let prop = &schema["properties"]["name"];
        assert_eq!(prop["type"], "string");
        assert_eq!(prop["pattern"], "^[A-Za-z0-9._-]{1,64}$");
        let __a = prop["description"].as_str().unwrap().contains("new job");
        assert!(__a, "{prop}");
        let __a0 = &json!({"task": "t", "preset": "finder", "name": "w1-qa"});
        let req = parse_agent_request(__a0, &templates).unwrap();
        assert_eq!(req.name.as_deref(), Some("w1-qa"));
        for bad in ["a b".to_owned(), "a/b".to_owned(), "a".repeat(65)] {
            let err = parse_agent_request(
                &json!({"task": "t", "preset": "finder", "name": bad}),
                &templates,
            )
            .unwrap_err();
            assert!(matches!(err, SubagentError::InvalidName(_)), "{bad}: {err}");
        }
        // With job_id the name is ignored (continue keeps the stored name).
        let req = parse_agent_request(
            &json!({"task": "t", "job_id": "s_1", "name": "other"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.name, None);
    }
}
