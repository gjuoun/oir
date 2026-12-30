mod suite {
    use serde_json::json;

    use super::super::spawn_fixture;
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{Context, Limits, Template, prepare_spawn};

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

    fn spawn(
        store: &mut crate::kernel::store::Store,
        sid: &str,
        parent_cwd: &std::path::Path,
        input: &serde_json::Value,
    ) -> Result<crate::kernel::subagent::SpawnPlan, String> {
        let parent_head = store.head_path(sid).unwrap();
        prepare_spawn(
            store,
            sid,
            parent_cwd,
            "call_1",
            input,
            &parent_head,
            Subagents::On,
            0,
            &Limits::default(),
            "group/flash",
            &worker_templates(),
            None,
        )
        .map_err(|e| e.to_string())
    }

    #[test]
    fn subagent_workdir_absolute_and_relative_set_child_cwd() {
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-abs");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        // Absolute workdir.
        let plan = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker", "workdir": sub.to_string_lossy()}),
        )
        .unwrap();
        assert_eq!(plan.cwd, sub);
        let child = store.get_session(&plan.job_id).unwrap().expect("child");
        assert_eq!(child.cwd, sub.to_string_lossy());
        // Relative workdir resolves against the parent cwd.
        let plan = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker", "workdir": "sub"}),
        )
        .unwrap();
        assert_eq!(plan.cwd, sub);
        let child = store.get_session(&plan.job_id).unwrap().expect("child");
        assert_eq!(child.cwd, sub.to_string_lossy());
    }

    #[test]
    fn subagent_workdir_absent_or_blank_inherits_parent_cwd() {
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-none");
        let plan = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker"}),
        )
        .unwrap();
        assert_eq!(plan.cwd.as_path(), &*dir);
        assert_eq!(plan.request.workdir, None);
        let plan = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker", "workdir": "   "}),
        )
        .unwrap();
        assert_eq!(plan.cwd.as_path(), &*dir);
        assert_eq!(plan.request.workdir, None);
    }

    #[test]
    fn subagent_workdir_missing_or_file_errors_without_spawn() {
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-bad");
        let err = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker", "workdir": "nope-missing"}),
        )
        .unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        let file = dir.join("afile");
        std::fs::write(&file, "x").unwrap();
        let err = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker", "workdir": file.to_string_lossy()}),
        )
        .unwrap_err();
        assert!(err.contains("is not a directory"), "{err}");
        let spawns = store
            .head_path(&sid)
            .unwrap()
            .iter()
            .filter(|e| e.kind == crate::kernel::subagent::KIND_SPAWN)
            .count();
        assert_eq!(spawns, 0, "bad workdir must not record a spawn");
    }

    #[test]
    fn subagent_workdir_ignored_on_resume() {
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-resume");
        let plan = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "t", "preset": "worker"}),
        )
        .unwrap();
        let resumed = spawn(
            &mut store,
            &sid,
            &dir,
            &json!({"task": "again", "job_id": plan.job_id, "workdir": "nope-missing"}),
        )
        .unwrap();
        assert!(resumed.resumed);
        assert_eq!(resumed.cwd.as_path(), &*dir);
    }
}
