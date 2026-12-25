use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::kernel::types::ToolClass;

use super::{ToolCtx, execute, specs};

mod bash;
#[cfg(not(feature = "image"))]
mod lite;
#[cfg(feature = "image")]
mod read_image;
#[cfg(feature = "image")]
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
        ("read", ToolClass::Read, vec!["path"]),
        ("write", ToolClass::Write, vec!["path", "content"]),
        (
            "edit",
            ToolClass::Write,
            vec!["path", "old_string", "new_string"],
        ),
        ("bash", ToolClass::Shell, vec!["command"]),
        ("process", ToolClass::Shell, vec!["action"]),
        ("agent", ToolClass::Meta, vec!["task"]),
        ("codemode", ToolClass::Meta, vec!["code"]),
        ("list_mcp_resources", ToolClass::Meta, vec![]),
        ("read_mcp_resource", ToolClass::Meta, vec!["server", "uri"]),
    ];
    assert_eq!(list.len(), expected.len());
    for (spec, (name, class, required)) in list.iter().zip(expected) {
        assert_eq!(spec.name, name);
        assert_eq!(spec.class, class);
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
    assert_eq!(
        list[3].schema["properties"]["timeout_ms"]["description"],
        "ms (default 120000, max 1800000)"
    );
    assert_eq!(list[6].name, "codemode");
    assert_eq!(list[6].class, ToolClass::Meta);
    let required: Vec<&str> = list[6].schema["required"]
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
    let out = execute("agent", &json!({"task": "x"}), &ctx).await;
    assert!(out.is_error);
    assert!(out.content.contains("turn loop"), "{}", out.content);
}

#[tokio::test]
async fn tools_read_text_offset_and_dir() {
    let tmp = TempDir::new("read");
    std::fs::write(tmp.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(tmp.path().join("empty.txt"), "").unwrap();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("sub/x.txt"), "x\n").unwrap();
    let ctx = tmp.ctx();

    let full = execute("read", &json!({"path": "a.txt"}), &ctx).await;
    assert!(!full.is_error, "{}", full.content);
    assert_eq!(full.content, "     1\tone\n     2\ttwo\n     3\tthree\n");

    let window = execute(
        "read",
        &json!({"path": "a.txt", "offset": 2, "limit": 1}),
        &ctx,
    )
    .await;
    assert!(!window.is_error);
    assert_eq!(
        window.content,
        "     2\ttwo\n[showing lines 2-2 of 3; continue with offset=3]\n"
    );

    let empty = execute("read", &json!({"path": "empty.txt"}), &ctx).await;
    assert!(!empty.is_error);
    assert_eq!(empty.content, "[empty file]\n");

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
    assert_eq!(read.content, "     1\tone\n     2\ttwo\n");

    let edited = execute(
        "edit",
        &json!({"path": "d/f.txt", "old_string": "two", "new_string": "2"}),
        &ctx,
    )
    .await;
    assert!(!edited.is_error, "{}", edited.content);
    assert_eq!(
        edited.content,
        "Edited d/f.txt: 1 replacement (first at line 2)"
    );
    let change = edited.change.expect("edit change");
    assert_eq!(change.path, target);
    assert_eq!(change.before.as_deref(), Some("one\ntwo\n"));
    assert_eq!(change.after, "one\n2\n");

    let missing = execute(
        "edit",
        &json!({"path": "d/f.txt", "old_string": "zzz", "new_string": "x"}),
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
        &json!({"path": "d/multi.txt", "old_string": "x", "new_string": "y"}),
        &ctx,
    )
    .await;
    assert!(ambiguous.is_error);
    assert!(ambiguous.content.contains("matches 3 places"));

    let all = execute(
        "edit",
        &json!({
            "path": "d/multi.txt",
            "old_string": "x",
            "new_string": "y",
            "replace_all": true
        }),
        &ctx,
    )
    .await;
    assert!(!all.is_error, "{}", all.content);
    assert_eq!(
        all.content,
        "Edited d/multi.txt: 3 replacements (first at line 1)"
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("d/multi.txt")).unwrap(),
        "y y y\n"
    );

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
