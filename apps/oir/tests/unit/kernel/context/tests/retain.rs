use super::*;
use crate::kernel::mcp::tests::fixtures::TempDir;
use crate::kernel::retain::{self, RETAIN_THRESHOLD, RetainCtx};
use crate::kernel::store::{AppendOptions, SessionOptions, Store};
use serde_json::{Value, json};

fn big_lines(count: usize) -> String {
    let mut s = String::new();
    for i in 0..count {
        let tag = match i {
            5 => "HEAD-MARKER",
            420 => "MIDDLE-MARKER",
            835 => "TAIL-MARKER",
            _ => "filler-line",
        };
        s.push_str(&format!(
            "{tag} row {i:04} abcdefghijklmnopqrstuvwxyz0123456789\n"
        ));
    }
    s
}

fn projected_tool_content(msgs: &Value) -> String {
    let arr = msgs.as_array().expect("messages array");
    arr.iter()
        .filter_map(|m| m["content"].as_array())
        .flat_map(|blocks| blocks.iter())
        .find(|b| b["type"] == "tool_result")
        .and_then(|b| b["content"].as_str())
        .expect("tool_result content")
        .to_owned()
}

fn note_path(content: &str) -> std::path::PathBuf {
    let marker = "The full output is saved at ";
    let rest = &content[content.find(marker).expect("note path") + marker.len()..];
    std::path::PathBuf::from(&rest[..rest.find(';').expect("path end")])
}

#[tokio::test]
async fn retain_projection_previews_and_full_text_reads_back() {
    let tmp = TempDir::new("retain-proj");
    let mut store = Store::open(":memory:").expect("memory store");
    let sid = store
        .create_session(&tmp.path().to_string_lossy(), SessionOptions::default())
        .expect("session");
    let original = big_lines(840);
    assert!(
        original.len() > 40_000 && original.len() <= 50_000,
        "fixture len {}",
        original.len()
    );
    store
        .append(
            &sid,
            kind::USER,
            r#"{"text":"go"}"#,
            AppendOptions::default(),
        )
        .expect("user");
    let assistant = json!({"content":[{"type":"tool_use","id":"call-1","name":"read","input":{"path":"big.txt"}}]})
        .to_string();
    store
        .append(&sid, kind::ASSISTANT, &assistant, AppendOptions::default())
        .expect("assistant");
    let payload = json!({"tool_use_id":"call-1","name":"read","content":original,"is_error":false})
        .to_string();
    let ev = store
        .append(
            &sid,
            kind::TOOL_RESULT,
            &payload,
            AppendOptions {
                tainted: true,
                ..Default::default()
            },
        )
        .expect("tool result");
    let path = store.head_path(&sid).expect("head path");
    let stored = path
        .iter()
        .find(|e| e.kind == kind::TOOL_RESULT)
        .expect("stored result");
    assert_eq!(stored.payload, payload, "store keeps the full payload");
    assert!(stored.payload.contains("MIDDLE-MARKER"));
    let rctx = RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some(sid.clone()),
    };
    let msgs = agent::build_messages_with(&path, Some(&rctx));
    let content = projected_tool_content(&msgs);
    assert!(
        content.len() <= RETAIN_THRESHOLD && content.len() <= 3_700,
        "projected len {}",
        content.len()
    );
    assert!(content.contains("HEAD-MARKER"));
    assert!(content.contains("TAIL-MARKER"));
    assert!(!content.contains("MIDDLE-MARKER"));
    assert!(content.contains("[… "), "elision marker");
    assert!(content.contains("The full output is saved at "));
    assert!(content.contains("read (start_line/end_line) or search it with bash (grep)"));
    let full_path = note_path(&content);
    let expected = tmp
        .path()
        .join("tool-output")
        .join(&sid)
        .join(format!("retained-read-{}.txt", ev.id));
    assert_eq!(full_path, expected, "deterministic retained path");
    assert_eq!(
        std::fs::read_to_string(&full_path).expect("retained file"),
        original
    );
    let read_ctx = crate::tools::ToolCtx {
        cwd: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let p = full_path.to_string_lossy().into_owned();
    let head = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 1, "end_line": 10}),
        &read_ctx,
    )
    .await;
    assert!(head.content.contains("HEAD-MARKER"), "{}", head.content);
    let mid = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 421, "end_line": 421}),
        &read_ctx,
    )
    .await;
    assert!(mid.content.contains("MIDDLE-MARKER"), "{}", mid.content);
    let tail = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 836, "end_line": 840}),
        &read_ctx,
    )
    .await;
    assert!(tail.content.contains("TAIL-MARKER"), "{}", tail.content);
}

#[test]
fn retain_threshold_keeps_small_results_whole() {
    let tmp = TempDir::new("retain-small");
    let rctx = RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some("sess-small".to_owned()),
    };
    let small = "a".repeat(RETAIN_THRESHOLD - 1);
    assert_eq!(retain::project("read", &small, 1, Some(&rctx)), small);
    let edge = "b".repeat(RETAIN_THRESHOLD);
    assert_eq!(retain::project("read", &edge, 2, Some(&rctx)), edge);
    assert_eq!(
        retain::projected_len("read", &edge, 2, Some(&rctx)),
        edge.len()
    );
    assert!(
        !tmp.path().join("tool-output").exists(),
        "small results create no retained file"
    );
    let over = "c".repeat(RETAIN_THRESHOLD + 1);
    let with_ctx = retain::project("read", &over, 3, Some(&rctx));
    assert!(with_ctx.len() < over.len());
    assert!(with_ctx.contains("The full output is saved at "));
    assert_eq!(
        retain::projected_len("read", &over, 3, Some(&rctx)),
        with_ctx.len()
    );
    let no_ctx = retain::project("read", &over, 3, None);
    assert!(!no_ctx.contains("The full output is saved at"));
    assert!(no_ctx.contains("[… "));
    assert_eq!(retain::projected_len("read", &over, 3, None), no_ctx.len());
    let tmp2 = TempDir::new("retain-noctx");
    let _unused = RetainCtx {
        data_dir: Some(tmp2.path().to_path_buf()),
        session: Some("s".to_owned()),
    };
    assert_eq!(retain::project("read", &over, 3, None), no_ctx);
    assert!(!tmp2.path().join("tool-output").exists());
}

#[test]
fn retain_event_tokens_count_projected_length() {
    let tmp = TempDir::new("retain-tokens");
    let rctx = RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some("sess-tok".to_owned()),
    };
    let original = big_lines(840);
    let payload = json!({"tool_use_id":"call-1","name":"read","content":original,"is_error":false})
        .to_string();
    let ev = ev_id(9, kind::TOOL_RESULT, &payload);
    let raw = 4 + tokens_of_bytes(original.len());
    let projected = retain::project("read", &original, 9, Some(&rctx));
    let expected = 4 + tokens_of_bytes(projected.len());
    assert_eq!(event_tokens_with(&ev, Some(&rctx)), expected);
    assert!(
        expected * 4 < raw,
        "projected {expected} tokens vs raw {raw}"
    );
    assert!(expected < 1_000, "projected {expected}");
    let plain = retain::project("read", &original, 9, None);
    assert_eq!(
        event_tokens_with(&ev, None),
        4 + tokens_of_bytes(plain.len())
    );
    let path = vec![user_id(1, "go"), asst_id(2), ev];
    let est = estimate_visible_with(&path, Some(&rctx));
    assert!(est >= expected && est < 1_200, "estimate {est}");
    let cut = choose_cut_with(&path, 0, 10, Some(&rctx));
    assert_eq!(cut, choose_cut(&path, 0, 10));
}
#[tokio::test]
async fn retain_materialize_rewrites_partial_file_and_keeps_complete() {
    let tmp = TempDir::new("retain-partial");
    let rctx = RetainCtx {
        data_dir: Some(tmp.path().to_path_buf()),
        session: Some("sess-partial".to_owned()),
    };
    let original = big_lines(840);
    let path = retain::retained_path("read", &original, 42, &rctx);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, &original.as_bytes()[..1234]).expect("partial");
    let projected = retain::project("read", &original, 42, Some(&rctx));
    assert!(projected.contains("HEAD-MARKER") && projected.contains("TAIL-MARKER"));
    assert_eq!(note_path(&projected), path, "note still points at it");
    assert_eq!(std::fs::read_to_string(&path).expect("rewritten"), original);
    let read_ctx = crate::tools::ToolCtx {
        cwd: tmp.path().to_path_buf(),
        ..Default::default()
    };
    let p = path.to_string_lossy().into_owned();
    let head = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 1, "end_line": 10}),
        &read_ctx,
    )
    .await;
    assert!(head.content.contains("HEAD-MARKER"), "{}", head.content);
    let mid = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 421, "end_line": 421}),
        &read_ctx,
    )
    .await;
    assert!(mid.content.contains("MIDDLE-MARKER"), "{}", mid.content);
    let tail = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 836, "end_line": 840}),
        &read_ctx,
    )
    .await;
    assert!(tail.content.contains("TAIL-MARKER"), "{}", tail.content);
    let before = std::fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    assert_eq!(
        retain::materialize("read", &original, 42, &rctx),
        Some(path.clone())
    );
    let after = std::fs::metadata(&path).expect("meta");
    assert_eq!(
        after.modified().expect("mtime"),
        before,
        "complete file untouched"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("bytes"), original);
}
