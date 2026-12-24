mod suite {
    use serde_json::json;

    use super::super::spawn_fixture;
    use crate::kernel::config::Subagents;
    use crate::kernel::subagent::{Limits, prepare_spawn};

    #[test]
    fn subagent_worktree_uses_git_runner_seam() {
        let (dir, mut store, sid, _assistant) = spawn_fixture("worktree");
        let parent_head = store.head_path(&sid).unwrap();
        let calls: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = calls.clone();
        let mut runner = move |args: &[&str]| -> Option<String> {
            seen.lock()
                .unwrap()
                .push(args.iter().map(std::string::ToString::to_string).collect());
            let joined = args.join(" ");
            if joined.contains("--show-toplevel") {
                Some("/repo/top".to_string())
            } else if joined.contains("rev-parse HEAD") {
                Some("abc123".to_string())
            } else if joined.contains("worktree add") {
                Some(String::new())
            } else {
                None
            }
        };
        let input = json!({"task": "work in isolation", "isolation": "worktree"});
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
        assert_eq!(plan.worktree_base, "abc123");
        assert!(plan.worktree_path.contains("worktrees"));
        assert!(plan.worktree_path.ends_with(&plan.child_id));
        assert_eq!(plan.cwd.to_string_lossy(), plan.worktree_path);
        let child = store.get_session(&plan.child_id).unwrap().unwrap();
        assert_eq!(child.cwd, plan.worktree_path);
        let recorded = calls.lock().unwrap().clone();
        assert_eq!(recorded.len(), 3, "{recorded:?}");
        assert!(
            recorded[0].contains(&"--show-toplevel".to_string()),
            "{recorded:?}"
        );
        assert!(
            recorded[2].contains(&"worktree".to_string()),
            "{recorded:?}"
        );
        assert!(
            recorded[2].contains(&format!("oir/{}", plan.child_id)),
            "{recorded:?}"
        );
        assert!(recorded[2].contains(&"abc123".to_string()), "{recorded:?}");
        // NotARepo mapping.
        let (_d2, mut store2, sid2, _a2) = spawn_fixture("worktree-norepo");
        let head2 = store2.head_path(&sid2).unwrap();
        let mut none_runner = |_args: &[&str]| -> Option<String> { None };
        let err = prepare_spawn(
            &mut store2,
            &sid2,
            &dir,
            "call_9",
            &json!({"task": "x", "isolation": "worktree"}),
            &head2,
            Subagents::On,
            0,
            &Limits::default(),
            &dir,
            "m",
            &mut none_runner,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("not inside a git repository"),
            "{err}"
        );
        // GitFailed mapping.
        let (_d3, mut store3, sid3, _a3) = spawn_fixture("worktree-fail");
        let head3 = store3.head_path(&sid3).unwrap();
        let mut fail_runner = |args: &[&str]| -> Option<String> {
            let joined = args.join(" ");
            if joined.contains("worktree add") {
                None
            } else if joined.contains("--show-toplevel") {
                Some("/repo/top".to_string())
            } else {
                Some("abc123".to_string())
            }
        };
        let err = prepare_spawn(
            &mut store3,
            &sid3,
            &dir,
            "call_9",
            &json!({"task": "x", "isolation": "worktree"}),
            &head3,
            Subagents::On,
            0,
            &Limits::default(),
            &dir,
            "m",
            &mut fail_runner,
        )
        .unwrap_err();
        assert!(err.to_string().contains("git worktree add failed"), "{err}");
    }
}
