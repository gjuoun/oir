mod suite {
    use serde_json::json;

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        AgentAction, Context, DEFAULT_CONTEXT, Limits, NAME, SubagentError, default_templates,
        parse_agent_request, parse_spawn_request, tool_description, tool_schema,
    };

    #[test]
    fn subagent_general_single_default_type() {
        assert_eq!(NAME, "general");
        assert_eq!(DEFAULT_CONTEXT, Context::Fresh);
        let req = parse_spawn_request(&json!({"task": "find x"})).unwrap();
        assert_eq!(req.context, Context::Fresh);
        assert!(req.background, "background defaults to true (OIR-94)");
        assert_eq!(req.subagent, "general");
        assert_eq!(req.action, AgentAction::Prompt);
        assert_eq!(req.child, None);
        // The legacy `type` input is ignored; `subagent` selects templates.
        for legacy in ["general", "explore", "worker", "bogus"] {
            let req = parse_spawn_request(&json!({"task": "t", "type": legacy})).unwrap();
            assert_eq!(req.task, "t", "{legacy}");
            assert_eq!(req.subagent, "general", "{legacy}");
        }
        // `worker` as a subagent name resolves to the general template.
        let req = parse_agent_request(
            &json!({"task": "t", "subagent": "worker"}),
            &default_templates(),
        )
        .unwrap();
        assert_eq!(req.subagent, "general");
    }

    #[test]
    fn subagent_request_actions_and_child_aliases() {
        let templates = default_templates();
        assert_eq!(AgentAction::Prompt.as_str(), "prompt");
        assert_eq!(AgentAction::Kill.as_str(), "kill");
        for alias in ["prompt", "run", "steer", "resume", "continue", "start"] {
            let req = parse_agent_request(
                &json!({"action": alias, "child": "s_1", "task": "focus on tests"}),
                &templates,
            )
            .unwrap();
            assert_eq!(req.action, AgentAction::Prompt, "{alias}");
            assert_eq!(req.child.as_deref(), Some("s_1"), "{alias}");
            assert_eq!(req.task, "focus on tests", "{alias}");
        }
        let req = parse_agent_request(
            &json!({"action": "prompt", "session_id": "s_2", "instruction": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.child.as_deref(), Some("s_2"), "session_id alias");
        assert_eq!(req.task, "x");
        let req = parse_agent_request(
            &json!({"child": "s_2", "child_id": "ignored", "task": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.child.as_deref(), Some("s_2"), "child wins over aliases");
        // With a child, subagent is ignored (continue/steer keeps its template).
        let req = parse_agent_request(
            &json!({"child": "s_1", "subagent": "bogus", "task": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.child.as_deref(), Some("s_1"));
        for alias in ["kill", "stop", "cancel"] {
            let req =
                parse_agent_request(&json!({"action": alias, "child": "s_3"}), &templates).unwrap();
            assert_eq!(req.action, AgentAction::Kill, "{alias}");
        }
        let kill =
            parse_agent_request(&json!({"action": "kill", "job_id": "s_3"}), &templates).unwrap();
        assert_eq!(kill.action, AgentAction::Kill);
        assert_eq!(kill.child.as_deref(), Some("s_3"));
        assert_eq!(kill.task, "");
        assert_eq!(
            parse_agent_request(&json!({"action": "kill"}), &templates),
            Err(SubagentError::MissingChild)
        );
        assert_eq!(
            parse_agent_request(&json!({"action": "prompt", "child": "s_1"}), &templates),
            Err(SubagentError::EmptyTask)
        );
        let bad = parse_agent_request(&json!({"action": "dance", "task": "t"}), &templates)
            .unwrap_err()
            .to_string();
        assert!(bad.contains("prompt or kill"), "{bad}");
        let unknown = parse_agent_request(&json!({"task": "t", "subagent": "bogus"}), &templates)
            .unwrap_err()
            .to_string();
        assert!(
            unknown.contains("bogus") && unknown.contains("available: general"),
            "{unknown}"
        );
    }

    #[test]
    fn subagent_schema_actions_and_description_matches_specs() {
        let templates = default_templates();
        let schema = tool_schema(Subagents::On, &templates);
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let props = schema["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "action",
                "background",
                "child",
                "context",
                "description",
                "subagent",
                "task"
            ]
        );
        assert_eq!(schema["required"], json!([]));
        assert_eq!(
            schema["properties"]["action"]["enum"],
            json!(["prompt", "kill"])
        );
        assert_eq!(schema["properties"]["subagent"]["enum"], json!(["general"]));
        let desc = tool_description(Subagents::On, &templates);
        assert!(desc.contains("- general \u{2014}"), "{desc}");
        assert!(!desc.contains("Types:"), "{desc}");
        let specs = crate::tools::specs();
        let agent = specs
            .iter()
            .find(|s| s.name == crate::kernel::subagent::TOOL_NAME)
            .expect("agent spec");
        assert_eq!(agent.description, desc);
        assert!(!tool_description(Subagents::Explicit, &templates).contains("Types:"));
        assert!(tool_description(Subagents::Explicit, &templates).contains("explicitly asks"));
        assert!(tool_description(Subagents::On, &[]).contains("No sub-agents are available."));
    }

    #[test]
    fn subagent_limits_depth_and_mode() {
        let limits = Limits::from_parts(6, 1);
        assert!(limits.can_spawn(Subagents::On, 0));
        assert!(!limits.can_spawn(Subagents::On, 1));
        assert!(!limits.can_spawn(Subagents::Off, 0));
        assert!(limits.can_spawn(Subagents::Explicit, 0));
        assert_eq!(
            limits.check_spawn(Subagents::Off, 0, true),
            Err(SubagentError::Disabled)
        );
        assert_eq!(
            limits.check_spawn(Subagents::On, 1, true),
            Err(SubagentError::DepthReached)
        );
        assert_eq!(
            Limits::from_parts(6, 0).check_spawn(Subagents::On, 0, true),
            Err(SubagentError::DepthReached)
        );
        let deep = Limits::from_parts(6, 2);
        assert_eq!(
            deep.check_spawn(Subagents::On, 1, false),
            Err(SubagentError::NotAllowedToSpawn)
        );
        assert!(deep.check_spawn(Subagents::On, 1, true).is_ok());
        assert_eq!(Limits::default(), Limits::from_parts(6, 1));
        assert_eq!(Limits::from_parts(0, 1).max_parallel, 1);
    }

    #[test]
    fn subagent_validation_errors() {
        assert_eq!(
            SubagentError::Disabled.to_string(),
            "sub-agents are turned off (config: subagents)"
        );
        assert!(
            SubagentError::NoSubagents
                .to_string()
                .contains("subagent_general")
        );
        assert!(
            SubagentError::DepthReached
                .to_string()
                .contains("subagent_max_depth")
        );
        assert!(
            SubagentError::NotAllowedToSpawn
                .to_string()
                .contains("does not allow")
        );
        let unknown = SubagentError::UnknownProfile {
            found: "bogus".to_owned(),
            known: "general".to_owned(),
        }
        .to_string();
        assert!(
            unknown.contains("bogus") && unknown.contains("available: general"),
            "{unknown}"
        );
        assert_eq!(
            SubagentError::InvalidContext(String::new()).to_string(),
            "context must be fresh or fork"
        );
        assert!(
            SubagentError::InvalidContext("x".into())
                .to_string()
                .contains("fresh or fork")
        );
        assert_eq!(SubagentError::EmptyTask.to_string(), "task is required");
        assert!(
            SubagentError::MissingChild
                .to_string()
                .contains("child is required")
        );
        assert!(
            SubagentError::UnknownChild {
                found: "s_x".to_owned()
            }
            .to_string()
            .contains("s_x")
        );
    }
}
