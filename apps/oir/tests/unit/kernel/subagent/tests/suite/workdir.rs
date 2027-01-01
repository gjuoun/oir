mod suite {
    use super::super::{child_of, spawn_fixture, worker_templates};
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{Limits, prepare_spawn};
    use serde_json::{Value, json};
    fn spawn(
        store: &mut crate::kernel::store::Store,
        sid: &str,
        parent_cwd: &std::path::Path,
        input: &Value,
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
            false,
        )
        .map_err(|e| e.to_string())
    }
    fn task(workdir: Option<&str>) -> Value {
        let mut input = json!({"task": "t", "preset": "worker"});
        if let Some(w) = workdir {
            input["workdir"] = json!(w);
        }
        input
    }
    #[test]
    fn subagent_workdir_cases() {
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-abs");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        for (case, workdir) in [
            ("absolute workdir", sub.to_string_lossy().into_owned()),
            (
                "relative workdir resolves against parent cwd",
                "sub".to_owned(),
            ),
        ] {
            let plan = spawn(&mut store, &sid, &dir, &task(Some(&workdir))).unwrap();
            assert_eq!(plan.cwd, sub, "{case}");
            let __a = &child_of(&store, &plan.job_id).cwd;
            let __b = &sub.to_string_lossy();
            assert_eq!(__a, __b, "{case}");
        }
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-none");
        for (case, input) in [("absent", task(None)), ("blank", task(Some("   ")))] {
            let plan = spawn(&mut store, &sid, &dir, &input).unwrap();
            assert_eq!(plan.cwd.as_path(), &*dir, "{case}");
            assert_eq!(plan.request.workdir, None, "{case}");
        }
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-bad");
        let file = dir.join("afile");
        std::fs::write(&file, "x").unwrap();
        for (case, workdir, needle) in [
            ("missing", "nope-missing".to_owned(), "does not exist"),
            (
                "file",
                file.to_string_lossy().into_owned(),
                "is not a directory",
            ),
        ] {
            let err = spawn(&mut store, &sid, &dir, &task(Some(&workdir))).unwrap_err();
            assert!(err.contains(needle), "{case}: {err}");
        }
        let spawns = store
            .head_path(&sid)
            .unwrap()
            .iter()
            .filter(|e| e.kind == crate::kernel::subagent::KIND_SPAWN)
            .count();
        assert_eq!(spawns, 0, "bad workdir must not record a spawn");
        let (dir, mut store, sid, _a) = spawn_fixture("workdir-resume");
        let plan = spawn(&mut store, &sid, &dir, &task(None)).unwrap();
        let mut resume = task(Some("nope-missing"));
        resume["task"] = json!("again");
        resume["job_id"] = json!(plan.job_id);
        let resumed = spawn(&mut store, &sid, &dir, &resume).unwrap();
        assert!(resumed.resumed);
        assert_eq!(resumed.cwd.as_path(), &*dir);
    }
}
