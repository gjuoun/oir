mod suite {
    use serde_json::json;

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        AgentAction, Context, DEFAULT_CONTEXT, Limits, NAME, PROMPT_NAME, STEER_NAME,
        SubagentError, TOOL_NAMES, default_templates, kill_description, kill_schema,
        parse_agent_request, parse_agent_request_for, parse_spawn_request, prompt_description,
        prompt_schema, steer_description, steer_schema,
    };

    #[test]
    fn subagent_general_single_default_type() {
        assert_eq!(NAME, "general");
        assert_eq!(DEFAULT_CONTEXT, Context::Fresh);
        let req = parse_spawn_request(&json!({"task": "find x"})).unwrap();
        assert_eq!(req.context, Context::Fresh);
        assert_eq!(req.preset, "general");
        assert_eq!(req.action, AgentAction::Prompt);
        assert_eq!(req.job_id, None);
        // The legacy `type` input is ignored; `preset` selects templates.
        for legacy in ["general", "explore", "worker", "bogus"] {
            let req = parse_spawn_request(&json!({"task": "t", "type": legacy})).unwrap();
            assert_eq!(req.task, "t", "{legacy}");
            assert_eq!(req.preset, "general", "{legacy}");
        }
        // `worker` as a preset name resolves to the general template.
        let req = parse_agent_request(
            &json!({"task": "t", "preset": "worker"}),
            &default_templates(),
        )
        .unwrap();
        assert_eq!(req.preset, "general");
    }

    #[test]
    fn subagent_request_actions_and_job_aliases() {
        let templates = default_templates();
        assert_eq!(AgentAction::Prompt.as_str(), "prompt");
        assert_eq!(AgentAction::Steer.as_str(), "steer");
        assert_eq!(AgentAction::Kill.as_str(), "kill");
        for alias in ["prompt", "run", "resume", "continue", "start"] {
            let req = parse_agent_request(
                &json!({"action": alias, "job_id": "s_1", "task": "focus on tests"}),
                &templates,
            )
            .unwrap();
            assert_eq!(req.action, AgentAction::Prompt, "{alias}");
            assert_eq!(req.job_id.as_deref(), Some("s_1"), "{alias}");
            assert_eq!(req.task, "focus on tests", "{alias}");
        }
        let req = parse_agent_request(
            &json!({"action": "prompt", "session_id": "s_2", "instruction": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.job_id.as_deref(), Some("s_2"), "session_id alias");
        assert_eq!(req.task, "x");
        let req = parse_agent_request(
            &json!({"job_id": "s_2", "child_id": "ignored", "task": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(
            req.job_id.as_deref(),
            Some("s_2"),
            "job_id wins over aliases"
        );
        // Tool name fixes the action (legacy `action` field ignored for the new names).
        let req =
            parse_agent_request_for(PROMPT_NAME, &json!({"task": "new work"}), &templates).unwrap();
        assert_eq!(req.action, AgentAction::Prompt);
        assert_eq!(req.job_id, None);
        let req = parse_agent_request_for(
            PROMPT_NAME,
            &json!({"action": "kill", "job_id": "s_1", "task": "continue it"}),
            &templates,
        )
        .unwrap();
        assert_eq!(
            req.action,
            AgentAction::Prompt,
            "tool name wins over action field"
        );
        let req = parse_agent_request_for(
            STEER_NAME,
            &json!({"job_id": "s_1", "task": "focus on tests"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.action, AgentAction::Steer);
        assert_eq!(req.job_id.as_deref(), Some("s_1"));
        assert_eq!(
            parse_agent_request_for(STEER_NAME, &json!({"task": "t"}), &templates),
            Err(SubagentError::MissingJobId)
        );
        assert_eq!(
            parse_agent_request_for(STEER_NAME, &json!({"job_id": "s_1"}), &templates),
            Err(SubagentError::EmptyTask)
        );
        let req = parse_agent_request(
            &json!({"action": "steer", "job_id": "s_1", "task": "focus"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.action, AgentAction::Steer, "legacy steer alias");
        // With a job_id, preset is ignored (continue keeps its preset).
        let req = parse_agent_request(
            &json!({"job_id": "s_1", "preset": "bogus", "task": "x"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.job_id.as_deref(), Some("s_1"));
        for alias in ["kill", "stop", "cancel"] {
            let req = parse_agent_request(&json!({"action": alias, "job_id": "s_3"}), &templates)
                .unwrap();
            assert_eq!(req.action, AgentAction::Kill, "{alias}");
        }
        let kill =
            parse_agent_request(&json!({"action": "kill", "job_id": "s_3"}), &templates).unwrap();
        assert_eq!(kill.action, AgentAction::Kill);
        assert_eq!(kill.job_id.as_deref(), Some("s_3"));
        assert_eq!(kill.task, "");
        assert_eq!(
            parse_agent_request(&json!({"action": "kill"}), &templates),
            Err(SubagentError::MissingJobId)
        );
        assert_eq!(
            parse_agent_request(&json!({"action": "prompt", "job_id": "s_1"}), &templates),
            Err(SubagentError::EmptyTask)
        );
        let bad = parse_agent_request(&json!({"action": "dance", "task": "t"}), &templates)
            .unwrap_err()
            .to_string();
        assert!(bad.contains("prompt, steer or kill"), "{bad}");
        let unknown = parse_agent_request(&json!({"task": "t", "preset": "bogus"}), &templates)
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
        let schema = prompt_schema(&templates);
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let props = schema["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["context", "job_id", "preset", "task"]);
        assert_eq!(schema["required"], json!(["task"]));
        assert_eq!(steer_schema()["required"], json!(["task", "job_id"]));
        assert_eq!(kill_schema()["required"], json!(["job_id"]));
        assert!(steer_description().contains("running or queued"));
        assert!(kill_description().contains("agent_prompt"));
        assert_eq!(schema["properties"]["preset"]["enum"], json!(["general"]));
        let desc = prompt_description(Subagents::On, &templates);
        assert!(desc.contains("Available presets:"), "{desc}");
        assert!(desc.contains("- general \u{2014}"), "{desc}");
        assert!(!desc.contains("Types:"), "{desc}");
        let specs = crate::tools::specs();
        let agent = specs
            .iter()
            .find(|s| s.name == PROMPT_NAME)
            .expect("agent_prompt spec");
        assert_eq!(agent.description, desc);
        for name in TOOL_NAMES {
            assert!(specs.iter().any(|s| s.name == name), "{name} spec");
        }
        assert!(!specs.iter().any(|s| s.name == "agent"));
        assert!(!prompt_description(Subagents::Explicit, &templates).contains("Types:"));
        assert!(prompt_description(Subagents::Explicit, &templates).contains("explicitly asks"));
        assert!(prompt_description(Subagents::On, &[]).contains("No presets are available."));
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
            "subagent jobs are turned off (config: subagents)"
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
        let unknown = SubagentError::UnknownPreset {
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
            SubagentError::MissingJobId
                .to_string()
                .contains("job_id is required")
        );
        assert!(
            SubagentError::UnknownJob {
                found: "s_x".to_owned()
            }
            .to_string()
            .contains("s_x")
        );
    }
}
