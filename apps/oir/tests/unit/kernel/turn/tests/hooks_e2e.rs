use super::*;
#[tokio::test]
async fn hooks_e2e_session_start_context_visible() {
    let mut fx = fixture("hooks-e2e-session-start");
    let marker = fx.dir.join("start-marker");
    let cmd = hook_script(
        &fx.dir,
        "start.sh",
        &format!(
            "cat >/dev/null; touch '{}'; printf '{{\"context\":\"e2e-session-ctx\"}}'",
            marker.display()
        ),
    );
    let mut p = params();
    p.hooks = Arc::new(vec![hook(HookEvent::SessionStart, cmd)]);
    let (base, bodies, server) = text_mock("ok");
    let cancel = CancellationToken::new();
    let outcome = run_turn_ok(&mut fx, "hello", &base, &p, &cancel).await;
    assert_stop(&outcome, "end_turn");
    assert!(marker.exists());
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 1);
    has(&logged[0], "e2e-session-ctx");
    server.abort();
}
#[tokio::test]
#[allow(unsafe_code)]
async fn hooks_e2e_config_file_loads_hooks() {
    if std::env::var_os("OIR_HOOKS_E2E_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current test exe");
        let output = std::process::Command::new(exe)
            .args([
                "--exact",
                "kernel::turn::tests::hooks_e2e::hooks_e2e_config_file_loads_hooks",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("OIR_HOOKS_E2E_CHILD", "1")
            .output()
            .expect("spawn child test");
        assert!(output.status.success());
        return;
    }
    let mut fx = fixture("hooks-e2e-config-file");
    let config_home = fx.dir.join("config-home");
    let work = fx.dir.join("work");
    std::fs::create_dir_all(&config_home).expect("create config home");
    std::fs::create_dir_all(&work).expect("create work dir");
    let __a0 = "cat >/dev/null; printf '{\"context\":\"config-file-ctx\"}'";
    let cmd = hook_script(&work, "start.sh", __a0);
    let config_body = json!({ "hooks": { "session_start": [cmd] } });
    std::fs::write(config_home.join("config.json"), config_body.to_string())
        .expect("write config.json");
    let __t0 = config_home.display().to_string();
    let env = std::collections::BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), __t0),
        ("HOME".to_string(), fx.dir.display().to_string()),
    ]);
    let __a0 = &work;
    let __a1 = &crate::kernel::config::CliOverrides::default();
    let cfg = crate::kernel::config::load_with(__a0, __a1, &env).expect("load config");
    assert_eq!(cfg.hooks.len(), 1);
    assert_eq!(cfg.hooks[0].event, HookEvent::SessionStart);
    let mut p = params();
    p.hooks = Arc::new(cfg.hooks);
    let (base, bodies, server) = text_mock("ok");
    let cancel = CancellationToken::new();
    let outcome = run_turn_collect_t(
        &mut fx,
        "hello",
        opts_for(&base),
        &p,
        &cancel,
        &tool_ctx(&work),
    )
    .await
    .0
    .expect("turn timeout")
    .expect("turn ok");
    assert_stop(&outcome, "end_turn");
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 1);
    has(&logged[0], "config-file-ctx");
    server.abort();
}
#[tokio::test]
async fn hooks_e2e_user_prompt_block() {
    let mut fx = fixture("hooks-e2e-prompt-block");
    let marker = fx.dir.join("prompt-marker");
    let cmd = hook_script(
        &fx.dir,
        "prompt.sh",
        &format!(
            "cat >/dev/null; touch '{}'; printf 'e2e-blocked' >&2; exit 2",
            marker.display()
        ),
    );
    let mut p = params();
    p.hooks = Arc::new(vec![hook(HookEvent::UserPrompt, cmd)]);
    let (base, bodies, server) = text_mock("never");
    let cancel = CancellationToken::new();
    let outcome = run_turn_ok(&mut fx, "please block me", &base, &p, &cancel).await;
    assert_stop(&outcome, "blocked");
    assert!(marker.exists());
    assert_eq!(bodies.lock().expect("bodies").len(), 0);
    assert_eq!(kinds(&fx.store, &fx.sid), [] as [std::string::String; 0]);
    server.abort();
}
#[tokio::test]
async fn hooks_e2e_before_tool_exit2_prevents_write() {
    let mut fx = fixture("hooks-e2e-before-tool");
    let __a0 = "cat >/dev/null; printf 'policy says no' >&2; exit 2";
    let cmd = hook_script(&fx.dir, "before.sh", __a0);
    let mut spec = hook(HookEvent::BeforeTool, cmd);
    spec.matcher = "write".to_owned();
    let mut p = params();
    p.hooks = Arc::new(vec![spec]);
    let (base, bodies, server) = sse_mock(vec![
        tool_call_sse(
            "call_1",
            "write",
            r#"{"path":"blocked-ok.txt","content":"nope"}"#,
        ),
        text_sse("finished"),
    ]);
    let cancel = CancellationToken::new();
    let outcome = run_turn_ok(&mut fx, "write a file", &base, &p, &cancel).await;
    assert_stop(&outcome, "end_turn");
    assert!(!fx.dir.join("blocked-ok.txt").exists());
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 2);
    has(&logged[1], "blocked by hook policy");
    server.abort();
}
