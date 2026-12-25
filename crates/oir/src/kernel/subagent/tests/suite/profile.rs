mod suite {
    use serde_json::json;

    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, DEFAULT_CONTEXT, Limits, MAX_STEPS, NAME, SubagentError, parse_spawn_request,
        tool_description, tool_schema,
    };

    #[test]
    fn subagent_worker_single_type() {
        assert_eq!(NAME, "worker");
        assert_eq!(MAX_STEPS, 50);
        assert_eq!(DEFAULT_CONTEXT, Context::Fresh);
        let req = parse_spawn_request(&json!({"task": "find x"})).unwrap();
        assert_eq!(req.context, Context::Fresh);
        assert!(!req.worktree);
        assert!(req.background, "background defaults to true (OIR-94)");
        // Old type values and unknown ones are ignored: one type only.
        for legacy in ["general", "explore", "worker", "bogus"] {
            let req = parse_spawn_request(&json!({"task": "t", "type": legacy})).unwrap();
            assert_eq!(req.task, "t", "{legacy}");
            assert_eq!(req.context, Context::Fresh, "{legacy}");
        }
    }

    #[test]
    fn subagent_schema_has_no_type_and_description_matches_specs() {
        let schema = tool_schema(Subagents::On);
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let props = schema["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "background",
                "context",
                "description",
                "isolation",
                "output_schema",
                "task"
            ]
        );
        assert_eq!(schema["required"], json!(["task"]));
        let desc = tool_description(Subagents::On);
        assert!(!desc.contains("Types:"), "{desc}");
        let specs = crate::tools::specs();
        let agent = specs
            .iter()
            .find(|s| s.name == crate::kernel::subagent::TOOL_NAME)
            .expect("agent spec");
        assert_eq!(agent.description, desc);
        assert!(!tool_description(Subagents::Explicit).contains("Types:"));
        assert!(tool_description(Subagents::Explicit).contains("explicitly asks"));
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
        }
        .to_string();
        assert!(
            unknown.contains("bogus") && unknown.contains("known: worker"),
            "{unknown}"
        );
        assert!(!unknown.contains("general") && !unknown.contains("explore"));
        assert_eq!(
            SubagentError::InvalidContext(String::new()).to_string(),
            "context must be fresh or fork"
        );
        assert!(
            SubagentError::InvalidContext("x".into())
                .to_string()
                .contains("fresh or fork")
        );
        assert!(
            SubagentError::InvalidIsolation("x".into())
                .to_string()
                .contains("none or worktree")
        );
        assert_eq!(SubagentError::EmptyTask.to_string(), "task is required");
        assert!(
            SubagentError::Worktree("git worktree add failed".into())
                .to_string()
                .contains("git worktree add failed")
        );
    }
}
