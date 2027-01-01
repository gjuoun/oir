use super::*;
#[tokio::test]
async fn hooks_run_cases() {
    let tmp = TempDir::new("stdin-env");
    let stdin_path = tmp.0.join("stdin.json");
    let env_path = tmp.0.join("env.txt");
    let body = format!(
        "cat > '{}'\nprintf '%s|%s|%s|%s|%s' \"$OIR_HOOK_EVENT\" \"$OIR_SESSION_ID\" \"$OIR_TOOL_NAME\" \"$OIR_FILE\" \"$OIR_MESSAGE\" > '{}'",
        stdin_path.display(),
        env_path.display()
    );
    let command = tmp.script("capture.sh", &body);
    let payload = json!({"event":"before_tool", "name":"write", "input":{"path":"a.txt"},
    "session_id":"sid-test", "message":"hi-msg"});
    let h = spec(HookEvent::BeforeTool, command);
    let out = go(&tmp.0, &[h], HookEvent::BeforeTool, &payload, "write").await;
    assert_eq!(out.answer, json!({}));
    let stdin_text = std::fs::read_to_string(&stdin_path).expect("stdin file");
    let captured: Value = serde_json::from_str(&stdin_text).expect("stdin json");
    assert_eq!(captured, payload);
    let env = std::fs::read_to_string(&env_path).expect("env file");
    assert_eq!(env, "before_tool|sid-test|write|a.txt|hi-msg");
    let tmp = TempDir::new("merge");
    let first_body = "cat >/dev/null; printf '{\"context\":\"first\",\"append\":\"a\"}'";
    let second_body = "cat >/dev/null; printf '{\"context\":\"second\",\"append\":\"b\"}'";
    let first = tmp.script("first.sh", first_body);
    let second = tmp.script("second.sh", second_body);
    let plain_body = "cat >/dev/null; printf 'plain-out'";
    let plain = tmp.script("plain.sh", plain_body);
    let specs = vec![
        spec(HookEvent::AfterTool, first),
        spec(HookEvent::AfterTool, second),
    ];
    let out = go(&tmp.0, &specs, HookEvent::AfterTool, &json!({}), "write").await;
    assert_eq!(out.answer["context"], "first\nsecond");
    assert_eq!(out.answer["append"], "a\nb");
    assert!(out.notices.is_empty(), "{:?}", out.notices);
    let specs = vec![spec(HookEvent::UserPrompt, plain.clone())];
    let out = go(&tmp.0, &specs, HookEvent::UserPrompt, &json!({}), "").await;
    assert_eq!(out.answer["context"], "plain-out");
    let specs = vec![spec(HookEvent::AfterTool, plain)];
    let out = go(&tmp.0, &specs, HookEvent::AfterTool, &json!({}), "write").await;
    assert_eq!(out.answer, json!({}));
    let __a = out.notices.iter().any(|n| n.contains("plain-out"));
    assert!(__a, "{:?}", out.notices);
    let tmp = TempDir::new("exit2");
    let err_body = "cat >/dev/null; printf 'why-err' >&2; exit 2";
    let out_body = "cat >/dev/null; printf 'why-out'; exit 2";
    let err_cmd = tmp.script("err.sh", err_body);
    let out_cmd = tmp.script("out.sh", out_body);
    for (event, field) in [
        (HookEvent::BeforeTool, "deny"),
        (HookEvent::UserPrompt, "block"),
        (HookEvent::Stop, "continue"),
        (HookEvent::AfterTool, "append"),
    ] {
        let h = spec(event, err_cmd.clone());
        let out = go(&tmp.0, &[h], event, &json!({}), "").await;
        assert_eq!(out.answer[field], "why-err", "{event:?}");
    }
    let h = spec(HookEvent::AfterTool, out_cmd);
    let out = go(&tmp.0, &[h], HookEvent::AfterTool, &json!({}), "write").await;
    assert_eq!(out.answer["append"], "why-out");
    for event in [HookEvent::SessionStart, HookEvent::Notification] {
        let h = spec(event, err_cmd.clone());
        let out = go(&tmp.0, &[h], event, &json!({}), "").await;
        assert_eq!(out.answer, json!({}), "{event:?}");
        let __a = out.notices.iter().any(|n| n.contains("why-err"));
        assert!(__a, "{event:?}: {:?}", out.notices);
    }
    let tmp = TempDir::new("exit1-timeout");
    let fail_body = "cat >/dev/null; printf 'oops' >&2; exit 1";
    let fail_cmd = tmp.script("fail.sh", fail_body);
    let slow_body = "cat >/dev/null; sleep 10";
    let slow_cmd = tmp.script("slow.sh", slow_body);
    let specs = vec![spec(HookEvent::AfterTool, fail_cmd)];
    let out = go(&tmp.0, &specs, HookEvent::AfterTool, &json!({}), "write").await;
    assert_eq!(out.answer, json!({}));
    let has_oops = out
        .notices
        .iter()
        .any(|n| n.contains("failed (exit 1)") && n.contains("oops"));
    assert!(has_oops, "{:?}", out.notices);
    let mut slow = spec(HookEvent::AfterTool, slow_cmd);
    slow.timeout_ms = 50;
    let started = Instant::now();
    let out = go(&tmp.0, &[slow], HookEvent::AfterTool, &json!({}), "write").await;
    let __a = out.notices.iter().any(|n| n.contains("timed out"));
    assert!(__a, "{:?}", out.notices);
    assert!(started.elapsed() < Duration::from_secs(5));
    let tmp = TempDir::new("deny-chain");
    let marker = tmp.0.join("second-ran");
    let first_body = "cat >/dev/null; printf '{\"deny\":\"stop\"}'";
    let first = tmp.script("first.sh", first_body);
    let second_body = format!("cat >/dev/null; touch '{}'", marker.display());
    let second = tmp.script("second.sh", &second_body);
    let specs = vec![
        spec(HookEvent::BeforeTool, first),
        spec(HookEvent::BeforeTool, second),
    ];
    let out = go(&tmp.0, &specs, HookEvent::BeforeTool, &json!({}), "write").await;
    assert_eq!(out.answer["deny"], "stop");
    assert!(!marker.exists(), "second hook must not run after deny");
    let tmp = TempDir::new("input-rewrite");
    let capture = tmp.0.join("captured.json");
    let first_body = "cat >/dev/null; printf '{\"input\":{\"path\":\"b.txt\"}}'";
    let first = tmp.script("first.sh", first_body);
    let second_body = format!("cat > '{}'", capture.display());
    let second = tmp.script("second.sh", &second_body);
    let specs = vec![
        spec(HookEvent::BeforeTool, first),
        spec(HookEvent::BeforeTool, second),
    ];
    let payload = json!({"event": "before_tool", "name": "write", "input": {"path": "a.txt"}});
    let out = go(&tmp.0, &specs, HookEvent::BeforeTool, &payload, "write").await;
    let __a = out.get_input().and_then(|v| v.get("path"));
    assert_eq!(__a, Some(&json!("b.txt")));
    let captured_text = std::fs::read_to_string(&capture).expect("captured");
    let captured: Value = serde_json::from_str(&captured_text).expect("captured json");
    assert_eq!(captured["input"]["path"], "b.txt");
    let tmp = TempDir::new("approval");
    let marker = tmp.0.join("ran");
    let body = format!("cat >/dev/null; touch '{}'", marker.display());
    let command = tmp.script("mark.sh", &body);
    let hook = spec(HookEvent::BeforeTool, command);
    let out = go(&tmp.0, &[hook], HookEvent::BeforeTool, &json!({}), "").await;
    let __a = marker.exists();
    assert!(__a, "hooks run with no permission gate (OIR-90)");
    assert!(out.notices.is_empty(), "{:?}", out.notices);
}
