use super::hooks_support::{hook, hook_script};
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
    let mut p = params(3);
    p.hooks = Arc::new(vec![hook(HookEvent::SessionStart, cmd)]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("ok"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    assert!(marker.exists(), "session_start hook script must have run");
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 1);
    assert!(logged[0].contains("e2e-session-ctx"), "{}", logged[0]);
    server.abort();
}

/// Runs in a child test process so OIR_CONFIG_DIR is set without racing
/// sibling tests that call config::load in the same process.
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
        assert!(
            output.status.success(),
            "child failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let mut fx = fixture("hooks-e2e-config-file");
    let config_home = fx.dir.join("config-home");
    let work = fx.dir.join("work");
    std::fs::create_dir_all(&config_home).expect("create config home");
    std::fs::create_dir_all(&work).expect("create work dir");
    let cmd = hook_script(
        &work,
        "start.sh",
        "cat >/dev/null; printf '{\"context\":\"config-file-ctx\"}'",
    );
    let config_body = json!({
        "hooks": { "session_start": [cmd] }
    });
    std::fs::write(config_home.join("config.json"), config_body.to_string())
        .expect("write config.json");
    // The child runs a single test with one thread, so mutating the
    // process env here is safe.
    // SAFETY: single-threaded child test process (--test-threads=1 spawned above).
    unsafe {
        std::env::set_var("OIR_CONFIG_DIR", &config_home);
    }
    let cfg = crate::kernel::config::load(&work, &crate::kernel::config::CliOverrides::default())
        .expect("load config");
    assert_eq!(cfg.hooks.len(), 1, "{:?}", cfg.hooks);
    assert_eq!(cfg.hooks[0].event, HookEvent::SessionStart);
    let mut p = params(3);
    p.hooks = Arc::new(cfg.hooks);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("ok"),
        )
    });
    let gate = GateCtx::new(&work, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "hello",
            &p,
            &gate,
            &tool_ctx(&work),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 1);
    assert!(logged[0].contains("config-file-ctx"), "{}", logged[0]);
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
    let mut p = params(3);
    p.hooks = Arc::new(vec![hook(HookEvent::UserPrompt, cmd)]);
    let (base, bodies, server) = start_mock(move |_n| {
        http_response(
            "200 OK",
            "content-type: text/event-stream\r\n",
            &text_sse("never"),
        )
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "please block me",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("blocked"));
    assert!(marker.exists(), "user_prompt hook script must have run");
    assert!(bodies.lock().expect("bodies").is_empty());
    assert_eq!(kinds(&fx.store, &fx.sid), [] as [std::string::String; 0]);
    server.abort();
}

#[tokio::test]
async fn hooks_e2e_before_tool_exit2_prevents_write() {
    let mut fx = fixture("hooks-e2e-before-tool");
    let cmd = hook_script(
        &fx.dir,
        "before.sh",
        "cat >/dev/null; printf 'policy says no' >&2; exit 2",
    );
    let mut spec = hook(HookEvent::BeforeTool, cmd);
    spec.matcher = "write".to_owned();
    let mut p = params(5);
    p.hooks = Arc::new(vec![spec]);
    let (base, bodies, server) = start_mock(move |n| {
        if n == 1 {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &tool_call_sse(
                    "call_1",
                    "write",
                    r#"{"path":"blocked-ok.txt","content":"nope"}"#,
                ),
            )
        } else {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                &text_sse("finished"),
            )
        }
    });
    let gate = GateCtx::new(&fx.dir, PermissionMode::Yolo);
    let cancel = CancellationToken::new();
    let outcome = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn(
            &mut fx.store,
            &fx.sid,
            "write a file",
            &p,
            &gate,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            &cancel,
            &mut |_t: &str| {},
        ),
    )
    .await
    .expect("turn timeout")
    .expect("turn ok");
    assert_eq!(outcome.stop_reason.as_deref(), Some("end_turn"));
    assert!(
        !fx.dir.join("blocked-ok.txt").exists(),
        "before_tool exit 2 must prevent the write"
    );
    let logged = bodies.lock().expect("bodies");
    assert_eq!(logged.len(), 2);
    assert!(
        logged[1].contains("blocked by hook policy"),
        "{}",
        logged[1]
    );
    server.abort();
}
