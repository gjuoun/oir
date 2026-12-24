use super::*;

#[test]
fn dispatch_gate_ctx_loads_permissions() {
    let dir = temp_dir("gate-ctx-loads");
    let oir_dir = dir.join(".oir");
    std::fs::create_dir_all(&oir_dir).expect("create .oir");
    std::fs::write(
        oir_dir.join("config.json"),
        r#"{"permissions":{"deny":["bash(rm -rf *)"]}}"#,
    )
    .expect("write project config");
    let project = oir_dir.join("config.json");
    let ctx =
        load_gate_ctx_with(&dir, PermissionMode::Yolo, None, &project).expect("load gate ctx");
    let verdict = crate::kernel::gate::check(
        &ctx,
        crate::kernel::types::ToolClass::Shell,
        "bash",
        &json!({ "command": "rm -rf /tmp/x" }),
    );
    assert_eq!(verdict.decision, Decision::Deny, "{verdict:?}");

    let bare = load_gate_ctx_with(&dir, PermissionMode::Yolo, None, &dir.join("missing.json"))
        .expect("absent files are fine");
    let ok = crate::kernel::gate::check(
        &bare,
        crate::kernel::types::ToolClass::Shell,
        "bash",
        &json!({ "command": "git status" }),
    );
    assert_eq!(ok.decision, Decision::Allow, "{ok:?}");

    std::fs::write(
        oir_dir.join("config.json"),
        r#"{"permissions":{"deny":"oops-not-an-array"}}"#,
    )
    .expect("write bad config");
    assert!(
        load_gate_ctx_with(&dir, PermissionMode::Yolo, None, &project).is_err(),
        "malformed permissions must fail loudly"
    );
}

#[test]
fn dispatch_user_config_path_follows_config_dir() {
    let dir = temp_dir("dispatch-config-dir");
    let cfg_dir = dir.join("profile");
    std::fs::create_dir_all(&cfg_dir).expect("create profile dir");
    let env = BTreeMap::from([("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string())]);
    let user_path = user_config_path_from(&env).expect("config path");
    assert_eq!(user_path, cfg_dir.join("config.json"));

    std::fs::write(&user_path, r#"{"permissions":{"deny":["bash(rm -rf *)"]}}"#)
        .expect("write user config");
    let cwd = dir.join("project");
    std::fs::create_dir_all(&cwd).expect("create cwd");
    let project = cwd.join(".oir").join("config.json");
    let ctx = load_gate_ctx_with(&cwd, PermissionMode::Yolo, Some(&user_path), &project)
        .expect("load gate ctx");
    let verdict = crate::kernel::gate::check(
        &ctx,
        crate::kernel::types::ToolClass::Shell,
        "bash",
        &json!({ "command": "rm -rf /tmp/x" }),
    );
    assert_eq!(verdict.decision, Decision::Deny, "{verdict:?}");
}
