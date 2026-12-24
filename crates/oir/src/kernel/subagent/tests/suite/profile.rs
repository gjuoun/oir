mod suite {
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        Context, Limits, SubagentError, builtin_profiles, find_profile, profile_names,
    };
    use crate::kernel::types::PermissionMode;

    #[test]
    fn subagent_profiles_builtins() {
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 2);
        let general = find_profile("general").expect("general");
        assert_eq!(general.max_steps, 50);
        assert_eq!(general.context, Context::Fresh);
        assert!(general.tools.is_none());
        assert!(general.mode.is_none());
        assert!(!general.spawn);
        assert_eq!(general.source, "builtin");
        let explore = find_profile("explore").expect("explore");
        assert_eq!(explore.max_steps, 40);
        assert_eq!(explore.mode, Some(PermissionMode::ReadOnly));
        assert_eq!(explore.tools, Some(vec!["read", "bash"]));
        assert!(!explore.spawn);
        assert!(explore.body.contains("never modify"));
        assert!(find_profile("nope").is_none());
        assert_eq!(profile_names(), ["general", "explore"]);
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
        let explore = find_profile("explore").unwrap();
        assert_eq!(
            deep.check_spawn(Subagents::On, 1, explore.spawn),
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
            unknown.contains("bogus") && unknown.contains("general"),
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
