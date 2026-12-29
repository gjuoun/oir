mod suite {
    use serde_json::json;

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        AgentAction, Context, DEFAULT_CONTEXT, Limits, PROMPT_NAME, STEER_NAME, SubagentError,
        TOOL_NAMES, Template, default_templates, kill_description, kill_schema,
        parse_agent_request, parse_agent_request_for, parse_spawn_request, prompt_description,
        prompt_schema, steer_description, steer_schema,
    };

    fn finder_templates() -> Vec<Template> {
        vec![
            crate::kernel::subagent::parse_template(
                "finder",
                "---\ndescription: finds things\n---\nFINDER BODY\n",
            )
            .unwrap(),
        ]
    }

    #[test]
    fn subagent_no_default_preset() {
        assert_eq!(DEFAULT_CONTEXT, Context::Fresh);
        assert!(default_templates().is_empty(), "no built-in template");
        // A new job without `preset` is an error listing available presets.
        let err = parse_spawn_request(&json!({"task": "find x"})).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        let templates = finder_templates();
        let err = parse_agent_request(&json!({"task": "find x"}), &templates).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        assert!(err.to_string().contains("available: finder"), "{err}");
        // The legacy `type` input does not select a preset either.
        let err =
            parse_agent_request(&json!({"task": "t", "type": "worker"}), &templates).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        // Naming a known preset works; an unknown one errors.
        let req =
            parse_agent_request(&json!({"task": "t", "preset": "finder"}), &templates).unwrap();
        assert_eq!(req.preset, "finder");
        assert_eq!(req.context, Context::Fresh);
        let err =
            parse_agent_request(&json!({"task": "t", "preset": "worker"}), &templates).unwrap_err();
        assert!(err.to_string().contains("available: finder"), "{err}");
        // With a job_id (resume), preset may be omitted.
        let req = parse_agent_request(&json!({"task": "t", "job_id": "s_1"}), &templates).unwrap();
        assert_eq!(req.preset, "");
        assert!(!req.preset_explicit);
    }

    #[test]
    fn subagent_request_actions_and_job_aliases() {
        let templates = finder_templates();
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
        let req = parse_agent_request_for(
            PROMPT_NAME,
            &json!({"task": "new work", "preset": "finder"}),
            &templates,
        )
        .unwrap();
        assert_eq!(req.action, AgentAction::Prompt);
        assert_eq!(req.job_id, None);
        // Missing preset on a new job errors and lists available presets.
        let err = parse_agent_request_for(PROMPT_NAME, &json!({"task": "new work"}), &templates)
            .unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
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
            unknown.contains("bogus") && unknown.contains("available: finder"),
            "{unknown}"
        );
    }

    #[test]
    fn subagent_schema_actions_and_description_matches_specs() {
        let templates = finder_templates();
        let schema = prompt_schema(&templates);
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let props = schema["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["context", "job_id", "preset", "task", "workdir"]);
        assert_eq!(schema["properties"]["workdir"]["type"], json!("string"));
        assert_eq!(schema["required"], json!(["task"]));
        assert_eq!(steer_schema()["required"], json!(["task", "job_id"]));
        assert_eq!(kill_schema()["required"], json!(["job_id"]));
        assert!(steer_description().contains("running or queued"));
        assert!(kill_description().contains("agent_prompt"));
        assert_eq!(schema["properties"]["preset"]["enum"], json!(["finder"]));
        let preset_desc = schema["properties"]["preset"]["description"]
            .as_str()
            .unwrap();
        assert!(
            preset_desc.contains("required for a new job"),
            "{preset_desc}"
        );
        let desc = prompt_description(Subagents::On, &templates);
        assert!(desc.contains("Available presets:"), "{desc}");
        assert!(desc.contains("- finder \u{2014}"), "{desc}");
        assert!(!desc.contains("default worker"), "{desc}");
        assert!(!desc.contains("Types:"), "{desc}");
        // The static spec uses the empty registry; live descriptions render per-turn.
        let specs = crate::tools::specs();
        let agent = specs.iter().find(|s| s.name == PROMPT_NAME).expect("spec");
        assert_eq!(
            agent.description,
            prompt_description(Subagents::On, &default_templates())
        );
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
        assert!(limits.can_spawn(Subagents::Explicit, 0));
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
            known: "finder".to_owned(),
        }
        .to_string();
        assert!(
            unknown.contains("bogus") && unknown.contains("available: finder"),
            "{unknown}"
        );
        let missing = SubagentError::MissingPreset {
            known: "finder".to_owned(),
        }
        .to_string();
        assert!(
            missing.contains("preset is required") && missing.contains("available: finder"),
            "{missing}"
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
