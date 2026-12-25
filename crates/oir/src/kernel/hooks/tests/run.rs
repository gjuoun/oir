use super::*;

#[tokio::test]
async fn hooks_captures_stdin_and_env() {
    let tmp = TempDir::new("stdin-env");
    let stdin_path = tmp.0.join("stdin.json");
    let env_path = tmp.0.join("env.txt");
    let command = tmp.script(
        "capture.sh",
        &format!(
            "cat > '{}'\nprintf '%s|%s|%s|%s|%s' \"$OIR_HOOK_EVENT\" \"$OIR_SESSION_ID\" \"$OIR_TOOL_NAME\" \"$OIR_FILE\" \"$OIR_MESSAGE\" > '{}'",
            stdin_path.display(),
            env_path.display()
        ),
    );
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let payload = json!({
        "event": "before_tool",
        "name": "write",
        "input": {"path": "a.txt"},
        "session_id": "sid-test",
        "message": "hi-msg"
    });
    let h = spec(HookEvent::BeforeTool, command);
    let out = run_hooks(&[h], HookEvent::BeforeTool, &payload, "write", &c).await;
    assert_eq!(out.answer, json!({}));
    let captured: Value =
        serde_json::from_str(&std::fs::read_to_string(&stdin_path).expect("stdin file"))
            .expect("stdin json");
    assert_eq!(captured, payload);
    let env = std::fs::read_to_string(&env_path).expect("env file");
    assert_eq!(env, "before_tool|sid-test|write|a.txt|hi-msg");
}

#[tokio::test]
async fn hooks_merges_json_and_plain_output() {
    let tmp = TempDir::new("merge");
    let first = tmp.script(
        "first.sh",
        "cat >/dev/null; printf '{\"context\":\"first\",\"append\":\"a\"}'",
    );
    let second = tmp.script(
        "second.sh",
        "cat >/dev/null; printf '{\"context\":\"second\",\"append\":\"b\"}'",
    );
    let plain = tmp.script("plain.sh", "cat >/dev/null; printf 'plain-out'");
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let specs = vec![
        spec(HookEvent::AfterTool, first),
        spec(HookEvent::AfterTool, second),
    ];
    let out = run_hooks(&specs, HookEvent::AfterTool, &json!({}), "write", &c).await;
    assert_eq!(out.answer["context"], "first\nsecond");
    assert_eq!(out.answer["append"], "a\nb");
    assert!(out.notices.is_empty(), "{:?}", out.notices);

    let out = run_hooks(
        &[spec(HookEvent::UserPrompt, plain.clone())],
        HookEvent::UserPrompt,
        &json!({}),
        "",
        &c,
    )
    .await;
    assert_eq!(out.answer["context"], "plain-out");

    let out = run_hooks(
        &[spec(HookEvent::AfterTool, plain)],
        HookEvent::AfterTool,
        &json!({}),
        "write",
        &c,
    )
    .await;
    assert_eq!(out.answer, json!({}));
    assert!(
        out.notices.iter().any(|n| n.contains("plain-out")),
        "{:?}",
        out.notices
    );
}

#[tokio::test]
async fn hooks_exit_two_maps_per_event() {
    let tmp = TempDir::new("exit2");
    let err_cmd = tmp.script("err.sh", "cat >/dev/null; printf 'why-err' >&2; exit 2");
    let out_cmd = tmp.script("out.sh", "cat >/dev/null; printf 'why-out'; exit 2");
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let cases = [
        (HookEvent::BeforeTool, "deny"),
        (HookEvent::UserPrompt, "block"),
        (HookEvent::Stop, "continue"),
        (HookEvent::AfterTool, "append"),
    ];
    for (event, field) in cases {
        let h = spec(event, err_cmd.clone());
        let out = run_hooks(&[h], event, &json!({}), "", &c).await;
        assert_eq!(out.answer[field], "why-err", "{event:?}");
    }
    let h = spec(HookEvent::AfterTool, out_cmd);
    let out = run_hooks(&[h], HookEvent::AfterTool, &json!({}), "write", &c).await;
    assert_eq!(out.answer["append"], "why-out");

    for event in [HookEvent::SessionStart, HookEvent::Notification] {
        let h = spec(event, err_cmd.clone());
        let out = run_hooks(&[h], event, &json!({}), "", &c).await;
        assert_eq!(out.answer, json!({}), "{event:?}");
        assert!(
            out.notices.iter().any(|n| n.contains("why-err")),
            "{event:?}: {:?}",
            out.notices
        );
    }
}

#[tokio::test]
async fn hooks_other_exit_is_notice_and_timeout_kills() {
    let tmp = TempDir::new("exit1-timeout");
    let fail_cmd = tmp.script("fail.sh", "cat >/dev/null; printf 'oops' >&2; exit 1");
    let slow_cmd = tmp.script("slow.sh", "cat >/dev/null; sleep 10");
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let out = run_hooks(
        &[spec(HookEvent::AfterTool, fail_cmd)],
        HookEvent::AfterTool,
        &json!({}),
        "write",
        &c,
    )
    .await;
    assert_eq!(out.answer, json!({}));
    assert!(
        out.notices
            .iter()
            .any(|n| n.contains("failed (exit 1)") && n.contains("oops")),
        "{:?}",
        out.notices
    );

    let mut slow = spec(HookEvent::AfterTool, slow_cmd);
    slow.timeout_ms = 50;
    let started = Instant::now();
    let out = run_hooks(&[slow], HookEvent::AfterTool, &json!({}), "write", &c).await;
    assert!(
        out.notices.iter().any(|n| n.contains("timed out")),
        "{:?}",
        out.notices
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn hooks_deny_stops_chain() {
    let tmp = TempDir::new("deny-chain");
    let marker = tmp.0.join("second-ran");
    let first = tmp.script("first.sh", "cat >/dev/null; printf '{\"deny\":\"stop\"}'");
    let second = tmp.script(
        "second.sh",
        &format!("cat >/dev/null; touch '{}'", marker.display()),
    );
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let specs = vec![
        spec(HookEvent::BeforeTool, first),
        spec(HookEvent::BeforeTool, second),
    ];
    let out = run_hooks(&specs, HookEvent::BeforeTool, &json!({}), "write", &c).await;
    assert_eq!(out.answer["deny"], "stop");
    assert!(!marker.exists(), "second hook must not run after deny");
}

#[tokio::test]
async fn hooks_input_rewrite_visible_to_next() {
    let tmp = TempDir::new("input-rewrite");
    let capture = tmp.0.join("captured.json");
    let first = tmp.script(
        "first.sh",
        "cat >/dev/null; printf '{\"input\":{\"path\":\"b.txt\"}}'",
    );
    let second = tmp.script("second.sh", &format!("cat > '{}'", capture.display()));
    let cancel = CancellationToken::new();
    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let specs = vec![
        spec(HookEvent::BeforeTool, first),
        spec(HookEvent::BeforeTool, second),
    ];
    let payload = json!({"event": "before_tool", "name": "write", "input": {"path": "a.txt"}});
    let out = run_hooks(&specs, HookEvent::BeforeTool, &payload, "write", &c).await;
    assert_eq!(
        out.get_input().and_then(|v| v.get("path")),
        Some(&json!("b.txt"))
    );
    let captured: Value =
        serde_json::from_str(&std::fs::read_to_string(&capture).expect("captured"))
            .expect("captured json");
    assert_eq!(captured["input"]["path"], "b.txt");
}

#[tokio::test]
async fn hooks_untrusted_approval_modes_and_rules() {
    let tmp = TempDir::new("approval");
    let marker = tmp.0.join("ran");
    let command = tmp.script(
        "mark.sh",
        &format!("cat >/dev/null; touch '{}'", marker.display()),
    );
    let mut untrusted = spec(HookEvent::BeforeTool, command.clone());
    untrusted.trusted = false;
    let cancel = CancellationToken::new();

    let rules = Rules::default();
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &rules);
    let out = run_hooks(
        &[untrusted.clone()],
        HookEvent::BeforeTool,
        &json!({}),
        "",
        &c,
    )
    .await;
    assert!(!marker.exists());
    assert!(
        out.notices.iter().any(|n| n.contains("hook skipped")),
        "{:?}",
        out.notices
    );

    let c = ctx(&tmp.0, &cancel, PermissionMode::ReadOnly, &rules);
    let out = run_hooks(
        &[untrusted.clone()],
        HookEvent::BeforeTool,
        &json!({}),
        "",
        &c,
    )
    .await;
    assert!(!marker.exists());
    assert!(
        out.notices.iter().any(|n| n.contains("read-only")),
        "{:?}",
        out.notices
    );

    let c = ctx(&tmp.0, &cancel, PermissionMode::Yolo, &rules);
    let out = run_hooks(
        &[untrusted.clone()],
        HookEvent::BeforeTool,
        &json!({}),
        "",
        &c,
    )
    .await;
    assert!(marker.exists(), "yolo runs project hooks");
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    let _ = std::fs::remove_file(&marker);

    let mut allow_rules = Rules::default();
    let mut rule = crate::kernel::rules::parse(Effect::Allow, &format!("hook({})", command.trim()))
        .expect("parse rule");
    rule.trusted = true;
    allow_rules.add(rule);
    let c = ctx(&tmp.0, &cancel, PermissionMode::Ask, &allow_rules);
    let _ = run_hooks(
        &[untrusted.clone()],
        HookEvent::BeforeTool,
        &json!({}),
        "",
        &c,
    )
    .await;
    assert!(marker.exists(), "trusted allow rule runs project hook");
    let _ = std::fs::remove_file(&marker);

    let mut deny_rules = Rules::default();
    let mut rule = crate::kernel::rules::parse(Effect::Deny, &format!("hook({})", command.trim()))
        .expect("parse deny rule");
    rule.trusted = true;
    deny_rules.add(rule);
    let c = ctx(&tmp.0, &cancel, PermissionMode::Yolo, &deny_rules);
    let out = run_hooks(&[untrusted], HookEvent::BeforeTool, &json!({}), "", &c).await;
    assert!(!marker.exists(), "deny rule beats yolo");
    assert!(
        out.notices.iter().any(|n| n.contains("denied by rule")),
        "{:?}",
        out.notices
    );
}
