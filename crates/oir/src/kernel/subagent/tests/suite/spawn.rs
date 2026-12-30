mod suite {
    use serde_json::{Value, json};

    use super::super::{spawn_fixture, stub_resolver};
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{Context, KIND_SPAWN, Limits, Template, prepare_spawn};

    fn worker_templates() -> Vec<Template> {
        vec![Template {
            name: "worker".to_owned(),
            description: "test worker".to_owned(),
            model: None,
            effort: None,
            context: Context::Fresh,
            tools: None,
            prompt: "WORKER BODY".to_owned(),
        }]
    }

    #[test]
    fn subagent_spawn_fresh_creates_child_session() {
        let (dir, mut store, sid, _assistant) = spawn_fixture("fresh");
        let parent_head = store.head_path(&sid).unwrap();
        let input = json!({"task": "find the thing", "preset": "worker"});
        let plan = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_1",
            &input,
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap();
        assert_eq!(plan.job_id.len(), 8, "{}", plan.job_id);
        assert!(plan.job_id.starts_with("s_"));
        assert!(
            plan.job_id[2..]
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        );
        let child = store
            .get_session(&plan.job_id)
            .unwrap()
            .expect("child session");
        assert_eq!(child.parent_session, sid);
        assert_eq!(child.spawn_event, plan.spawn_event_id);
        assert_eq!(child.agent, "worker");
        assert_eq!(child.cwd, dir.to_string_lossy());
        assert_eq!(child.head, None);
        assert_eq!(child.title, "find the thing");
        let parent_events = store.head_path(&sid).unwrap();
        let spawn_ev = parent_events
            .iter()
            .find(|e| e.kind == KIND_SPAWN)
            .expect("spawn event");
        assert_eq!(Some(spawn_ev.id), plan.spawn_event_id);
        let payload: Value = serde_json::from_str(&spawn_ev.payload).unwrap();
        assert_eq!(payload["job_id"], plan.job_id);
        assert_eq!(payload["call_id"], "call_1");
        assert_eq!(payload["preset"], "worker");
        assert_eq!(payload["job_id"], plan.job_id);
        assert!(payload.get("session_id").is_none(), "{payload}");
        assert_eq!(payload["context"], "fresh");
        assert_eq!(store.head_path(&plan.job_id).unwrap(), []);
    }

    #[test]
    fn subagent_spawn_fork_anchors_on_parent_assistant() {
        let (dir, mut store, sid, assistant) = spawn_fixture("fork");
        let parent_head = store.head_path(&sid).unwrap();
        let input = json!({"task": "continue research", "preset": "worker", "context": "fork"});
        let plan = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_1",
            &input,
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap();
        let child = store
            .get_session(&plan.job_id)
            .unwrap()
            .expect("child session");
        // Seeded tool_results hang off the parent assistant anchor, so the
        // child head path anchors on it (head itself moved to the last seed).
        assert_ne!(child.head, Some(assistant.id));
        let child_path = store.head_path(&plan.job_id).unwrap();
        let kinds: Vec<&str> = child_path.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["user", "assistant", "tool_result", "tool_result"],
            "{child_path:?}"
        );
        assert_eq!(
            child_path[1].id, assistant.id,
            "fork anchor is the parent assistant"
        );
        assert_eq!(child_path[2].parent_id, Some(assistant.id));
        let seed: Value = serde_json::from_str(&child_path[2].payload).unwrap();
        assert_eq!(seed["tool_use_id"], "call_1");
        assert!(
            seed["content"]
                .as_str()
                .unwrap()
                .contains("forked subagent job (worker)"),
            "{seed}"
        );
        assert!(
            seed["content"]
                .as_str()
                .unwrap()
                .contains("continue research"),
            "{seed}"
        );
        let sib: Value = serde_json::from_str(&child_path[3].payload).unwrap();
        assert_eq!(sib["tool_use_id"], "call_2");
        assert_eq!(sib["name"], "read");
        assert!(
            sib["content"]
                .as_str()
                .unwrap()
                .contains("handled by the parent"),
            "{sib}"
        );
        let parent_path = store.path(assistant.id).unwrap();
        assert_eq!(
            parent_path.len(),
            2,
            "inherited history is parent user+assistant"
        );
    }

    #[test]
    fn subagent_spawn_resume_reuses_child_session() {
        let (dir, mut store, sid, _assistant) = spawn_fixture("resume");
        let parent_head = store.head_path(&sid).unwrap();
        let plan = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_1",
            &json!({"task": "find the thing", "preset": "worker"}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap();
        let resumed = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_2",
            &json!({"task": "again", "job_id": plan.job_id}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap();
        assert!(resumed.resumed);
        assert_eq!(resumed.job_id, plan.job_id);
        assert_eq!(resumed.template.name, "worker");
        let spawns = store
            .head_path(&sid)
            .unwrap()
            .iter()
            .filter(|e| e.kind == KIND_SPAWN)
            .count();
        assert_eq!(spawns, 1, "resume creates no new spawn event");
        let err = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_3",
            &json!({"task": "x", "job_id": "s_nope"}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("s_nope"), "{err}");
        let other = store
            .create_session(
                &dir.to_string_lossy(),
                crate::kernel::store::SessionOptions::default(),
            )
            .unwrap();
        let err2 = prepare_spawn(
            &mut store,
            &other,
            &dir,
            "call_4",
            &json!({"task": "x", "job_id": plan.job_id}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(err2.contains("unknown job"), "{err2}");
    }

    #[test]
    fn subagent_spawn_custom_template_model_and_defaults() {
        let templates = vec![Template {
            name: "finder".to_owned(),
            description: "finds things".to_owned(),
            model: Some("m2".to_owned()),
            effort: Some("low".to_owned()),
            context: Context::Fresh,
            tools: None,
            prompt: "FINDER BODY".to_owned(),
        }];
        let resolver = stub_resolver();
        let (dir, mut store, sid, _assistant) = spawn_fixture("custom-template");
        let parent_head = store.head_path(&sid).unwrap();
        let plan = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_1",
            &json!({"task": "find", "preset": "finder"}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &templates,
            Some(&resolver),
        )
        .unwrap();
        assert!(!plan.resumed);
        assert_eq!(plan.template.name, "finder");
        assert_eq!(plan.template.prompt, "FINDER BODY");
        let child = store.get_session(&plan.job_id).unwrap().expect("child");
        assert_eq!(child.agent, "finder");
        let parent_events = store.head_path(&sid).unwrap();
        let spawn_ev = parent_events
            .iter()
            .find(|e| e.kind == KIND_SPAWN)
            .expect("spawn");
        let payload: Value = serde_json::from_str(&spawn_ev.payload).unwrap();
        assert_eq!(payload["preset"], "finder");
        assert_eq!(payload["description"], "finds things");
        assert_eq!(payload["model"], "m2", "template model override wins");
        let err = prepare_spawn(
            &mut store,
            &sid,
            &dir,
            "call_2",
            &json!({"task": "x", "preset": "bogus"}),
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &templates,
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("bogus") && err.contains("available: finder"),
            "{err}"
        );
    }
}
