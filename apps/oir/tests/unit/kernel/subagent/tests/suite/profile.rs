mod suite {
    use super::super::finder_templates;
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{
        AgentAction, AgentRequest, Context, DEFAULT_CONTEXT, Limits, PROMPT_NAME, STEER_NAME,
        SubagentError, TOOL_NAMES, default_templates, kill_description, kill_schema,
        parse_agent_request, parse_agent_request_for, parse_spawn_request, prompt_description,
        prompt_schema, steer_description, steer_schema,
    };
    use serde_json::{Value, json};
    fn parse(input: &Value) -> Result<AgentRequest, SubagentError> {
        parse_agent_request(input, &finder_templates())
    }
    fn parse_for(tool: &str, input: &Value) -> Result<AgentRequest, SubagentError> {
        parse_agent_request_for(tool, input, &finder_templates())
    }
    fn parse_ok(input: &Value) -> AgentRequest {
        parse(input).unwrap()
    }
    fn parse_ok_for(tool: &str, input: &Value) -> AgentRequest {
        parse_for(tool, input).unwrap()
    }
    macro_rules! req_cases {
        ($( $name:expr, $input:expr, $check:expr );+ $(;)?) => {
            $( let req = parse_ok(&$input); assert!($check(&req), "{}", $name); )+
        };
    }
    #[test]
    fn subagent_profile_cases() {
        assert_eq!(DEFAULT_CONTEXT, Context::Fresh);
        assert!(default_templates().is_empty(), "no built-in template");
        // A new job without `preset` is an error listing available presets.
        let err = parse_spawn_request(&json!({"task": "find x"})).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        let err = parse(&json!({"task": "find x"})).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        assert!(err.to_string().contains("available: finder"), "{err}");
        // The legacy `type` input does not select a preset either.
        let input = json!({"task": "t", "type": "worker"});
        let err = parse(&input).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        // Naming a known preset works; an unknown one errors.
        req_cases! {
            "known preset finder", json!({"task": "t", "preset": "finder"}),
                |r: &AgentRequest| r.preset == "finder" && r.context == Context::Fresh;
            "resume without preset", json!({"task": "t", "job_id": "s_1"}),
                |r: &AgentRequest| r.preset.is_empty() && !r.preset_explicit
        }
        let input = json!({"task": "t", "preset": "worker"});
        let err = parse(&input).unwrap_err();
        assert!(err.to_string().contains("available: finder"), "{err}");
        for (action, expected) in [
            (AgentAction::Prompt, "prompt"),
            (AgentAction::Steer, "steer"),
            (AgentAction::Kill, "kill"),
        ] {
            assert_eq!(action.as_str(), expected, "{action:?}");
        }
        for alias in ["prompt", "run", "resume", "continue", "start"] {
            let req =
                parse_ok(&json!({"action": alias, "job_id": "s_1", "task": "focus on tests"}));
            assert_eq!(req.action, AgentAction::Prompt, "{alias}");
            assert_eq!(req.job_id.as_deref(), Some("s_1"), "{alias}");
            assert_eq!(req.task, "focus on tests", "{alias}");
        }
        req_cases! {
            "session_id alias", json!({"action": "prompt", "session_id": "s_2", "instruction": "x"}),
                |r: &AgentRequest| r.job_id.as_deref() == Some("s_2") && r.task == "x";
            "job_id wins over aliases", json!({"job_id": "s_2", "child_id": "ignored", "task": "x"}),
                |r: &AgentRequest| r.job_id.as_deref() == Some("s_2");
            "legacy steer alias", json!({"action": "steer", "job_id": "s_1", "task": "focus"}),
                |r: &AgentRequest| r.action == AgentAction::Steer;
            "preset ignored with job_id", json!({"job_id": "s_1", "preset": "bogus", "task": "x"}),
                |r: &AgentRequest| r.job_id.as_deref() == Some("s_1");
            "kill alias", json!({"action": "kill", "job_id": "s_3"}),
                |r: &AgentRequest| r.action == AgentAction::Kill;
            "stop alias", json!({"action": "stop", "job_id": "s_3"}),
                |r: &AgentRequest| r.action == AgentAction::Kill;
            "cancel alias", json!({"action": "cancel", "job_id": "s_3"}),
                |r: &AgentRequest| r.action == AgentAction::Kill;
            "kill fields", json!({"action": "kill", "job_id": "s_3"}),
                |r: &AgentRequest| r.action == AgentAction::Kill && r.job_id.as_deref() == Some("s_3") && r.task.is_empty()
        }
        // Tool name fixes the action (legacy `action` field ignored for the new names).
        let input = json!({"task": "new work", "preset": "finder"});
        let req = parse_ok_for(PROMPT_NAME, &input);
        assert_eq!(req.action, AgentAction::Prompt);
        assert_eq!(req.job_id, None);
        // Missing preset on a new job errors and lists available presets.
        let err = parse_for(PROMPT_NAME, &json!({"task": "new work"})).unwrap_err();
        assert!(matches!(err, SubagentError::MissingPreset { .. }), "{err}");
        let input = json!({"action": "kill", "job_id": "s_1", "task": "continue it"});
        let req = parse_ok_for(PROMPT_NAME, &input);
        let __m = "tool name wins over action field";
        assert_eq!(req.action, AgentAction::Prompt, "{__m}");
        let input = json!({"job_id": "s_1", "task": "focus on tests"});
        let req = parse_ok_for(STEER_NAME, &input);
        assert_eq!(req.action, AgentAction::Steer);
        assert_eq!(req.job_id.as_deref(), Some("s_1"));
        let input = json!({"task": "t"});
        let __a = parse_for(STEER_NAME, &input);
        assert_eq!(__a, Err(SubagentError::MissingJobId));
        let input = json!({"job_id": "s_1"});
        assert_eq!(parse_for(STEER_NAME, &input), Err(SubagentError::EmptyTask));
        let __a = parse(&json!({"action": "kill"}));
        assert_eq!(__a, Err(SubagentError::MissingJobId));
        let input = json!({"action": "prompt", "job_id": "s_1"});
        assert_eq!(parse(&input), Err(SubagentError::EmptyTask));
        let bad = parse(&json!({"action": "dance", "task": "t"}))
            .unwrap_err()
            .to_string();
        assert!(bad.contains("prompt, steer or kill"), "{bad}");
        let unknown = parse(&json!({"task": "t", "preset": "bogus"}))
            .unwrap_err()
            .to_string();
        let __a = unknown.contains("bogus") && unknown.contains("available: finder");
        assert!(__a, "{unknown}");
        let templates = finder_templates();
        let schema = prompt_schema(&templates);
        assert!(schema["properties"].get("type").is_none(), "{schema}");
        let props = schema["properties"].as_object().unwrap();
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        let __a = keys.join(",");
        assert_eq!(__a, "context,job_id,name,preset,task,timeout_ms,workdir");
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
        let __a = preset_desc.contains("required for a new job");
        assert!(__a, "{preset_desc}");
        for (mode, needle, present) in [
            (Subagents::On, "Available presets:", true),
            (Subagents::On, "- finder \u{2014}", true),
            (Subagents::On, "default worker", false),
            (Subagents::On, "Types:", false),
            (Subagents::Explicit, "Types:", false),
            (Subagents::Explicit, "explicitly asks", true),
        ] {
            let desc = prompt_description(mode, &templates);
            let __a = desc.contains(needle);
            assert_eq!(__a, present, "{mode:?} {needle:?}: {desc}");
        }
        assert!(prompt_description(Subagents::On, &[]).contains("No presets are available."));
        // The static spec uses the empty registry; live descriptions render per-turn.
        let specs = crate::tools::specs();
        let agent = specs.iter().find(|s| s.name == PROMPT_NAME).expect("spec");
        let __a = &agent.description;
        let __b = &prompt_description(Subagents::On, &default_templates());
        assert_eq!(__a, __b);
        for name in TOOL_NAMES {
            assert!(specs.iter().any(|s| s.name == name), "{name} spec");
        }
        assert!(!specs.iter().any(|s| s.name == "agent"));
        // Rule 14 (OIR-175): only the root (depth 0) may spawn.
        let limits = Limits::from_parts(6);
        for (mode, depth, expected) in [
            (Subagents::On, 0, true),
            (Subagents::On, 1, false),
            (Subagents::Explicit, 0, true),
            (Subagents::Explicit, 2, false),
        ] {
            let __a = limits.can_spawn(mode, depth);
            assert_eq!(__a, expected, "{mode:?} depth={depth}");
        }
        for (depth, explicit, expected) in [
            (1, true, Err(SubagentError::NotAllowedToSpawn)),
            (0, false, Err(SubagentError::NotAllowedToSpawn)),
        ] {
            let __a = limits.check_spawn(Subagents::On, depth, explicit);
            assert_eq!(__a, expected, "depth={depth}");
        }
        assert!(limits.check_spawn(Subagents::On, 0, true).is_ok());
        assert_eq!(Limits::default(), Limits::from_parts(6));
        assert_eq!(Limits::from_parts(0).max_parallel, 1);
        macro_rules! contains_cases {
            ($( $name:expr, $text:expr, $needles:expr );+ $(;)?) => {
                $( let text = $text; for needle in $needles { assert!(text.contains(needle), "{} missing {needle:?}: {text}", $name); } )+
            };
        }
        contains_cases! {
            "not allowed to spawn", SubagentError::NotAllowedToSpawn.to_string(), ["does not allow"];
            "unknown preset", SubagentError::UnknownPreset { found: "bogus".into(), known: "finder".into() }.to_string(), ["bogus", "available: finder"];
            "missing preset", SubagentError::MissingPreset { known: "finder".into() }.to_string(), ["preset is required", "available: finder"];
            "invalid context", SubagentError::InvalidContext("x".into()).to_string(), ["fresh or fork"];
            "missing job id", SubagentError::MissingJobId.to_string(), ["job_id is required"];
            "unknown job", SubagentError::UnknownJob { found: "s_x".into() }.to_string(), ["s_x"]
        }
        let __a = SubagentError::InvalidContext(String::new()).to_string();
        assert_eq!(__a, "context must be fresh or fork");
        assert_eq!(SubagentError::EmptyTask.to_string(), "task is required");
    }
}
