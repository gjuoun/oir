use super::{ToolCtx, execute, specs};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
mod bash;
mod bash_timeout;
mod edit;
mod media_read;
mod output;
mod read;
mod read_image;
mod read_image_resize;
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "oir-tools-{}-{tag}-{nanos}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn ctx(&self) -> ToolCtx {
        ToolCtx {
            cwd: self.0.clone(),
            ..ToolCtx::default()
        }
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[tokio::test]
async fn tools_specs_in_order() {
    let list = specs();
    let expected = [
        ("read", vec!["path"]),
        ("media_read", vec!["path"]),
        ("write", vec!["path", "content"]),
        ("edit", vec!["path", "edits"]),
        ("bash", vec!["command"]),
        ("job_list", vec![]),
        ("job_status", vec!["job_id"]),
        ("job_kill", vec!["job_id"]),
        ("process", vec!["action"]),
        ("agent_prompt", vec!["task"]),
        ("agent_steer", vec!["task", "job_id"]),
        ("agent_kill", vec!["job_id"]),
        ("codemode", vec!["code"]),
    ];
    assert_eq!(list.len(), expected.len());
    for (spec, (name, required)) in list.iter().zip(expected) {
        assert_eq!(spec.name, name);
        assert_ne!(spec.description, "");
        let actual: Vec<&str> = spec
            .schema
            .get("required")
            .and_then(Value::as_array)
            .map_or_default(|arr| {
                arr.iter()
                    .map(|v| v.as_str().expect("required string"))
                    .collect()
            });
        assert_eq!(actual, required);
    }
    let bash = &list[4];
    assert!(bash.schema["properties"].get("timeout_ms").is_some());
    assert!(bash.description.contains("30 s"), "{}", bash.description);
    assert!(
        bash.description.contains("background: true"),
        "{}",
        bash.description
    );
    assert!(
        bash.description.contains("job_status"),
        "{}",
        bash.description
    );
    let notify = &bash.schema["properties"]["notify"];
    assert_eq!(notify["type"], json!("boolean"), "{notify}");
    let notify_desc = notify["description"].as_str().unwrap_or("");
    assert!(notify_desc.contains("default true"), "{notify_desc}");
    assert!(notify_desc.contains("silent"), "{notify_desc}");
    assert!(
        bash.description.contains("bash-result"),
        "{}",
        bash.description
    );
    assert!(
        bash.description.contains("moved to the background"),
        "{}",
        bash.description
    );
    assert!(
        bash.description.contains("DO NOT POLL"),
        "{}",
        bash.description
    );
    let job_status = &list[6];
    assert!(
        job_status.description.contains("tail_lines"),
        "{}",
        job_status.description
    );
    assert!(
        job_status.schema["properties"]["tail_lines"]["description"]
            .as_str()
            .unwrap_or("")
            .contains("default 50")
    );
    let process = &list[8];
    assert!(
        process.description.contains("alias"),
        "{}",
        process.description
    );
    assert!(
        process.description.contains("bash-only"),
        "{}",
        process.description
    );
    assert!(
        process.description.contains("bash-result"),
        "{}",
        process.description
    );
    assert!(
        process.description.contains("DO NOT POLL"),
        "{}",
        process.description
    );
    assert!(
        process.description.contains("5 status/list job queries"),
        "{}",
        process.description
    );
    assert_eq!(list[12].name, "codemode");
    let required: Vec<&str> = list[12].schema["required"]
        .as_array()
        .expect("required array")
        .iter()
        .map(|v| v.as_str().expect("required string"))
        .collect();
    assert_eq!(required, vec!["code"]);
    let ctx = ToolCtx::default();
    let unknown = execute("no_such_tool", &json!({}), &ctx).await;
    assert!(unknown.is_error);
    assert!(unknown.content.contains("unknown tool"));
    assert!(unknown.content.contains("codemode"));
    let direct = execute("codemode", &json!({"code": "return 1"}), &ctx).await;
    assert!(direct.is_error);
    assert!(
        direct
            .content
            .contains("codemode must be invoked through the turn loop")
    );
}
#[tokio::test]
async fn tools_agent_execute_points_to_turn() {
    let ctx = ToolCtx::default();
    for name in [
        "agent_prompt",
        "agent_steer",
        "agent_kill",
        "agent",
        "job_list",
        "job_status",
        "job_kill",
    ] {
        let out = execute(name, &json!({"task": "x", "job_id": "s_1"}), &ctx).await;
        assert!(out.is_error, "{name}");
        assert!(out.content.contains("turn loop"), "{name}: {}", out.content);
    }
}
#[tokio::test]
async fn tools_read_text_window_and_dir() {
    let tmp = TempDir::new("read");
    std::fs::write(tmp.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(tmp.path().join("empty.txt"), "").unwrap();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("sub/x.txt"), "x\n").unwrap();
    let ctx = tmp.ctx();
    let full = execute("read", &json!({"path": "a.txt"}), &ctx).await;
    assert!(!full.is_error, "{}", full.content);
    assert_eq!(full.content, "a.txt#L1-3\n1:one\n2:two\n3:three");
    let window = execute(
        "read",
        &json!({"path": "a.txt", "start_line": 2, "end_line": 2}),
        &ctx,
    )
    .await;
    assert!(!window.is_error);
    assert_eq!(window.content, "a.txt#L2 of 3\n2:two");
    let empty = execute("read", &json!({"path": "empty.txt"}), &ctx).await;
    assert!(!empty.is_error);
    assert_eq!(empty.content, "empty.txt (empty)");
    let binary = execute("read", &json!({"path": "b.bin"}), &ctx).await;
    assert!(binary.is_error);
    assert!(
        binary
            .content
            .contains("looks like a binary file (3 bytes); not shown"),
        "{}",
        binary.content
    );
    let dir = execute("read", &json!({"path": "."}), &ctx).await;
    assert!(!dir.is_error);
    assert_eq!(dir.content, "a.txt\nb.bin\nempty.txt\nsub/\n");
}
#[tokio::test]
async fn tools_read_write_edit_roundtrip() {
    let tmp = TempDir::new("rw");
    let ctx = tmp.ctx();
    let target = tmp.path().join("d/f.txt");
    let written = execute(
        "write",
        &json!({"path": "d/f.txt", "content": "one\ntwo\n"}),
        &ctx,
    )
    .await;
    assert!(!written.is_error, "{}", written.content);
    assert_eq!(written.content, "Created d/f.txt (8 bytes, 3 lines)");
    let change = written.change.expect("write change");
    assert!(change.path.is_absolute());
    assert_eq!(change.path, target);
    assert_eq!(change.before, None);
    assert_eq!(change.after, "one\ntwo\n");

    let read = execute("read", &json!({"path": "d/f.txt"}), &ctx).await;
    assert_eq!(read.content, "d/f.txt#L1-2\n1:one\n2:two");

    let edited = execute(
        "edit",
        &json!({"path": "d/f.txt", "edits": [{"old_string": "two", "new_string": "2"}]}),
        &ctx,
    )
    .await;
    assert!(!edited.is_error, "{}", edited.content);
    assert_eq!(
        edited.content,
        "edited d/f.txt — replaced 1 block(s) (+1 -1)"
    );
    let change = edited.change.expect("edit change");
    assert_eq!(change.path, target);
    assert_eq!(change.before.as_deref(), Some("one\ntwo\n"));
    assert_eq!(change.after, "one\n2\n");

    let missing = execute(
        "edit",
        &json!({"path": "d/f.txt", "edits": [{"old_string": "zzz", "new_string": "x"}]}),
        &ctx,
    )
    .await;
    assert!(missing.is_error);
    assert!(missing.content.contains("not found"));

    let multi = execute(
        "write",
        &json!({"path": "d/multi.txt", "content": "x x x\n"}),
        &ctx,
    )
    .await;
    assert!(!multi.is_error);
    let ambiguous = execute(
        "edit",
        &json!({"path": "d/multi.txt", "edits": [{"old_string": "x", "new_string": "y"}]}),
        &ctx,
    )
    .await;
    assert!(ambiguous.is_error);
    assert!(ambiguous.content.contains("matches 3 places"));

    let overwrite = execute(
        "write",
        &json!({"path": "d/f.txt", "content": "final\n"}),
        &ctx,
    )
    .await;
    assert!(!overwrite.is_error);
    assert!(overwrite.content.starts_with("Overwrote d/f.txt"));
    let change = overwrite.change.expect("overwrite change");
    assert_eq!(change.before.as_deref(), Some("one\n2\n"));
    assert_eq!(change.after, "final\n");

    let ls = execute("read", &json!({"path": "."}), &ctx).await;
    assert_eq!(ls.content, "d/\n");
}
