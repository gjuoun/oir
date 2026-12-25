mod suite {
    use serde_json::{Value, json};

    use super::super::spawn_fixture;
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{KIND_SPAWN, Limits, prepare_spawn};

    #[test]
    fn subagent_spawn_fresh_creates_child_session() {
        let (dir, mut store, sid, _assistant) = spawn_fixture("fresh");
        let parent_head = store.head_path(&sid).unwrap();
        let input = json!({"task": "find the thing"});
        let mut runner = |_args: &[&str]| -> Option<String> { None };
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
            &dir,
            "group/flash",
            &mut runner,
        )
        .unwrap();
        let child = store
            .get_session(&plan.child_id)
            .unwrap()
            .expect("child session");
        assert_eq!(child.parent_session, sid);
        assert_eq!(child.spawn_event, plan.spawn_event_id);
        assert_eq!(child.agent, "worker");
        assert_eq!(child.cwd, dir.to_string_lossy());
        assert_eq!(child.head, "");
        assert_eq!(child.title, "find the thing");
        let parent_events = store.head_path(&sid).unwrap();
        let spawn_ev = parent_events
            .iter()
            .find(|e| e.kind == KIND_SPAWN)
            .expect("spawn event");
        assert_eq!(spawn_ev.id, plan.spawn_event_id);
        let payload: Value = serde_json::from_str(&spawn_ev.payload).unwrap();
        assert_eq!(payload["child"], plan.child_id);
        assert_eq!(payload["call_id"], "call_1");
        assert_eq!(payload["agent"], "worker");
        assert_eq!(payload["context"], "fresh");
        assert_eq!(store.head_path(&plan.child_id).unwrap(), []);
    }

    #[test]
    fn subagent_spawn_fork_anchors_on_parent_assistant() {
        let (dir, mut store, sid, assistant) = spawn_fixture("fork");
        let parent_head = store.head_path(&sid).unwrap();
        let input = json!({"task": "continue research", "type": "explore", "context": "fork"});
        let mut runner = |_args: &[&str]| -> Option<String> { None };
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
            &dir,
            "group/flash",
            &mut runner,
        )
        .unwrap();
        let child = store
            .get_session(&plan.child_id)
            .unwrap()
            .expect("child session");
        // Seeded tool_results hang off the parent assistant anchor, so the
        // child head path anchors on it (head itself moved to the last seed).
        assert_ne!(child.head, assistant.id);
        let child_path = store.head_path(&plan.child_id).unwrap();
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
        assert_eq!(child_path[2].parent_id, assistant.id);
        let seed: Value = serde_json::from_str(&child_path[2].payload).unwrap();
        assert_eq!(seed["tool_use_id"], "call_1");
        assert!(
            seed["content"]
                .as_str()
                .unwrap()
                .contains("forked sub-agent (worker)"),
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
        let parent_path = store.path(&assistant.id).unwrap();
        assert_eq!(
            parent_path.len(),
            2,
            "inherited history is parent user+assistant"
        );
    }
}
