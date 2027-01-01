mod suite {
    use super::super::{
        child_of, spawn_event_of, spawn_fixture, stub_resolver, tpl, worker_templates,
    };
    use crate::kernel::config::Subagents;
    use crate::kernel::store::Store;
    use crate::kernel::subagent::{Limits, SubagentError, Template, prepare_spawn};
    use serde_json::{Value, json};
    use std::path::Path;
    fn spawn_plan(
        store: &mut Store,
        sid: &str,
        dir: &Path,
        call: &str,
        input: &Value,
    ) -> Result<crate::kernel::subagent::SpawnPlan, SubagentError> {
        let head = store.head_path(sid).unwrap();
        spawn_plan_with(
            store,
            sid,
            dir,
            call,
            input,
            &head,
            &worker_templates(),
            None,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn spawn_plan_with(
        store: &mut Store,
        sid: &str,
        dir: &Path,
        call: &str,
        input: &Value,
        head: &[crate::kernel::store::Event],
        templates: &[Template],
        resolver: Option<&crate::kernel::catalog::ModelResolver>,
    ) -> Result<crate::kernel::subagent::SpawnPlan, SubagentError> {
        prepare_spawn(
            store,
            sid,
            dir,
            call,
            input,
            head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            templates,
            resolver,
            false,
        )
    }
    fn spawns(store: &Store, sid: &str) -> usize {
        store
            .head_path(sid)
            .unwrap()
            .iter()
            .filter(|e| e.kind == crate::kernel::subagent::KIND_SPAWN)
            .count()
    }
    macro_rules! eq_cases {
        ($( $name:expr, $got:expr, $want:expr );+ $(;)?) => {
            $( assert_eq!($got, $want, "{}", $name); )+
        };
    }
    #[test]
    fn subagent_spawn_cases() {
        let (dir, mut store, sid, _assistant) = spawn_fixture("fresh");
        let input = json!({"task": "find the thing", "preset": "worker"});
        let plan = spawn_plan(&mut store, &sid, &dir, "call_1", &input).unwrap();
        assert_eq!(plan.job_id.len(), 8, "{}", plan.job_id);
        assert!(plan.job_id.starts_with("s_"));
        assert!(
            plan.job_id[2..]
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        );
        let child = child_of(&store, &plan.job_id);
        eq_cases! {
            "parent_session", child.parent_session.clone(), sid;
            "spawn_event", child.spawn_event, plan.spawn_event_id;
            "agent", child.agent.clone(), "worker".to_owned();
            "cwd", child.cwd.clone(), dir.to_string_lossy().into_owned();
            "head", child.head, None;
            "title", child.title.clone(), "find the thing".to_owned()
        }
        let spawn_ev = spawn_event_of(&store, &sid);
        assert_eq!(Some(spawn_ev.id), plan.spawn_event_id);
        let payload: Value = serde_json::from_str(&spawn_ev.payload).unwrap();
        eq_cases! {
            "payload job_id", payload["job_id"].clone(), json!(plan.job_id);
            "payload call_id", payload["call_id"].clone(), json!("call_1");
            "payload preset", payload["preset"].clone(), json!("worker");
            "payload context", payload["context"].clone(), json!("fresh");
            "payload job_id duplicate", payload["job_id"].clone(), json!(plan.job_id)
        }
        assert!(payload.get("session_id").is_none(), "{payload}");
        assert_eq!(store.head_path(&plan.job_id).unwrap(), []);
        let (dir, mut store, sid, assistant) = spawn_fixture("fork");
        let input = json!({"task": "continue research", "preset": "worker", "context": "fork"});
        let plan = spawn_plan(&mut store, &sid, &dir, "call_1", &input).unwrap();
        let child = child_of(&store, &plan.job_id);
        // Seeded tool_results hang off the parent assistant anchor, so the
        // child head path anchors on it (head itself moved to the last seed).
        assert_ne!(child.head, Some(assistant.id));
        let child_path = store.head_path(&plan.job_id).unwrap();
        let kinds: Vec<&str> = child_path.iter().map(|e| e.kind.as_str()).collect();
        let __a = &kinds;
        let __b = &["user", "assistant", "tool_result", "tool_result"];
        assert_eq!(__a, __b, "{child_path:?}");
        let __m = "fork anchor is the parent assistant";
        assert_eq!(child_path[1].id, assistant.id, "{__m}");
        assert_eq!(child_path[2].parent_id, Some(assistant.id));
        let seed: Value = serde_json::from_str(&child_path[2].payload).unwrap();
        assert_eq!(seed["tool_use_id"], "call_1");
        for needle in ["forked subagent job (worker)", "continue research"] {
            assert!(seed["content"].as_str().unwrap().contains(needle), "{seed}");
        }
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
        let __a = parent_path.len();
        assert_eq!(__a, 2, "inherited history is parent user+assistant");
        let (dir, mut store, sid, _assistant) = spawn_fixture("resume");
        let first = json!({"task": "find the thing", "preset": "worker"});
        let plan = spawn_plan(&mut store, &sid, &dir, "call_1", &first).unwrap();
        let again = json!({"task": "again", "job_id": plan.job_id});
        let resumed = spawn_plan(&mut store, &sid, &dir, "call_2", &again).unwrap();
        assert!(resumed.resumed);
        assert_eq!(resumed.job_id, plan.job_id);
        assert_eq!(resumed.template.name, "worker");
        assert_eq!(spawns(&store, &sid), 1, "resume creates no new spawn event");
        let missing = json!({"task": "x", "job_id": "s_nope"});
        let __c1 = spawn_plan(&mut store, &sid, &dir, "call_3", &missing);
        let err = __c1.unwrap_err().to_string();
        assert!(err.contains("s_nope"), "{err}");
        let other = store
            .create_session(
                &dir.to_string_lossy(),
                crate::kernel::store::SessionOptions::default(),
            )
            .unwrap();
        let foreign = json!({"task": "x", "job_id": plan.job_id});
        let __g0 = spawn_plan(&mut store, &other, &dir, "call_4", &foreign).unwrap_err();
        let err2 = __g0.to_string();
        assert!(err2.contains("unknown job"), "{err2}");
        let mut finder = tpl("finder", "finds things", "FINDER BODY");
        finder.model = Some("m2".to_owned());
        finder.effort = Some("low".to_owned());
        let templates = vec![finder];
        let resolver = stub_resolver();
        let (dir, mut store, sid, _assistant) = spawn_fixture("custom-template");
        let head = store.head_path(&sid).unwrap();
        let input = json!({"task": "find", "preset": "finder"});
        let __a0 = &mut store;
        let __a1 = Some(&resolver);
        let __t = spawn_plan_with(__a0, &sid, &dir, "call_1", &input, &head, &templates, __a1);
        let plan = __t.unwrap();
        assert!(!plan.resumed);
        eq_cases! {
            "template name", plan.template.name.clone(), "finder".to_owned();
            "template prompt", plan.template.prompt.clone(), "FINDER BODY".to_owned()
        }
        let child = child_of(&store, &plan.job_id);
        assert_eq!(child.agent, "finder");
        let spawn_ev = spawn_event_of(&store, &sid);
        let payload: Value = serde_json::from_str(&spawn_ev.payload).unwrap();
        eq_cases! {
            "payload preset", payload["preset"].clone(), json!("finder");
            "payload description", payload["description"].clone(), json!("finds things");
            "payload model", payload["model"].clone(), json!("m2")
        }
        let bad = json!({"task": "x", "preset": "bogus"});
        let __a0 = &mut store;
        let __t = spawn_plan_with(__a0, &sid, &dir, "call_2", &bad, &head, &templates, None);
        let err = __t.unwrap_err().to_string();
        let __a = err.contains("bogus") && err.contains("available: finder");
        assert!(__a, "{err}");
    }
}
