use super::*;
#[tokio::test]
async fn dispatch_hook_cases() {
    let dir = TempDir::new("hook-before-deny");
    let body = "cat >/dev/null; printf 'no writes allowed' >&2; exit 2";
    let script = hook_script(&dir, "deny.sh", body);
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let input = json!({"path": "out.txt", "content": "x"});
    let out = exec_specs(&dir, "t1", "write", &input, &specs).await;
    assert!(out.is_error, "{out:?}");
    assert_eq!(out.content, "blocked by hook policy: no writes allowed");
    let __a = !dir.join("out.txt").exists();
    assert!(__a, "denied hook must not run the tool");
    let dir = TempDir::new("hook-before-rewrite");
    let body =
        "cat >/dev/null; printf '{\"input\":{\"path\":\"b.txt\",\"content\":\"rewritten\"}}'";
    let script = hook_script(&dir, "rewrite.sh", body);
    let specs = vec![hook(HookEvent::BeforeTool, script)];
    let input = json!({"path": "a.txt", "content": "orig"});
    let out = exec_specs(&dir, "t2", "write", &input, &specs).await;
    assert!(!out.is_error, "rewritten path must execute: {out:?}");
    let __a = !dir.join("a.txt").exists();
    assert!(__a, "original path must not be written");
    let written = std::fs::read_to_string(dir.join("b.txt")).expect("b.txt");
    assert_eq!(written, "rewritten");
    let dir = TempDir::new("hook-after");
    let replace_body = "cat >/dev/null; printf '{\"content\":\"replaced-result\"}'";
    let append_body = "cat >/dev/null; printf '{\"append\":\"extra-note\"}'";
    let replace = hook_script(&dir, "replace.sh", replace_body);
    let append = hook_script(&dir, "append.sh", append_body);
    let specs = vec![hook_with(HookEvent::AfterTool, replace, "write")];
    let input = json!({"path": "a.txt", "content": "hi"});
    let out = exec_specs(&dir, "t3", "write", &input, &specs).await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(out.content, "replaced-result");
    let specs = vec![hook_with(HookEvent::AfterTool, append, "write")];
    let input = json!({"path": "a.txt", "content": "hi2"});
    let out = exec_specs(&dir, "t4", "write", &input, &specs).await;
    assert!(!out.is_error, "{out:?}");
    let __a = out.content.ends_with("\n[after_tool hook]\nextra-note");
    assert!(__a, "{}", out.content);
    // The matcher excludes other tools: read result stays untouched.
    let out = exec_specs(&dir, "t5", "read", &json!({"path": "a.txt"}), &specs).await;
    assert!(!out.is_error, "{out:?}");
    let __a = !out.content.contains("[after_tool hook]");
    assert!(__a, "{}", out.content);
}
