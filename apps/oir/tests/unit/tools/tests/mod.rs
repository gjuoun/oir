use super::{ToolCtx, ToolOutput, specs};
use serde_json::{Value, json};
mod bash;
mod harness;
pub(super) use harness::{
    assert_contains_all, decoded_dims, encoded, exec, exec_err, exec_ok, job_id_of, kill_ok,
    noise_encoded, noise_png, png_bytes, poll_status, spilled_path,
};
mod bash_timeout;
mod edit;
mod media_read;
mod output;
mod read;
mod read_image;
mod read_image_resize;
mod retain;
use crate::kernel::mcp::tests::fixtures::TempDir;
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
        assert_eq!(actual, required, "{name}");
    }
    let bash = &list[4];
    assert!(bash.schema["properties"].get("timeout_ms").is_some());
    assert_contains_all(
        bash.description,
        &[
            "30 s",
            "background: true",
            "job_status",
            "bash-result",
            "moved to the background",
            "DO NOT POLL",
        ],
    );
    let notify = &bash.schema["properties"]["notify"];
    assert_eq!(notify["type"], json!("boolean"), "{notify}");
    let __a0 = &["default true", "silent"];
    assert_contains_all(notify["description"].as_str().unwrap_or(""), __a0);
    let job_status = &list[6];
    assert_contains_all(job_status.description, &["tail_lines"]);
    assert!(
        job_status.schema["properties"]["tail_lines"]["description"]
            .as_str()
            .unwrap_or("")
            .contains("default 50")
    );
    assert_eq!(list[8].name, "agent_prompt");
    assert_eq!(list[11].name, "codemode");
    let __c1 = list[11].schema["required"].as_array();
    let __c2 = __c1.expect("required array");
    let __c3 = __c2.iter().map(|v| v.as_str().expect("required string"));
    let required: Vec<&str> = __c3.collect();
    assert_eq!(required, vec!["code"]);
    let ctx = ToolCtx::default();
    let unknown = exec_err(&ctx, "no_such_tool", json!({})).await;
    assert_contains_all(&unknown.content, &["unknown tool", "codemode"]);
    let direct = exec_err(&ctx, "codemode", json!({"code": "return 1"})).await;
    assert!(
        direct
            .content
            .contains("codemode must be invoked through the turn loop")
    );
    // Agent tools point at the turn loop:
    for name in [
        "agent_prompt",
        "agent_steer",
        "agent_kill",
        "agent",
        "job_list",
        "job_status",
        "job_kill",
    ] {
        let out = exec_err(&ctx, name, json!({"task": "x", "job_id": "s_1"})).await;
        assert!(out.content.contains("turn loop"), "{name}: {}", out.content);
    }
}
#[tokio::test]
async fn tools_read_text_window_and_dir() {
    // Full/window/empty/binary read cases live in read.rs/read_image.rs;
    // this keeps the directory-listing assertion (unique here).
    let tmp = TempDir::new("read");
    std::fs::write(tmp.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(tmp.path().join("empty.txt"), "").unwrap();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("sub/x.txt"), "x\n").unwrap();
    assert_eq!(
        exec_ok(&tmp.ctx(), "read", json!({"path": "."}))
            .await
            .content,
        "a.txt\nb.bin\nempty.txt\nsub/\n"
    );
}
#[tokio::test]
async fn tools_read_write_edit_roundtrip() {
    let tmp = TempDir::new("rw");
    let ctx = tmp.ctx();
    let target = tmp.path().join("d/f.txt");
    let written = exec_ok(
        &ctx,
        "write",
        json!({"path": "d/f.txt", "content": "one\ntwo\n"}),
    )
    .await;
    assert_eq!(written.content, "Created d/f.txt (8 bytes, 3 lines)");
    let change = written.change.expect("write change");
    assert!(change.path.is_absolute());
    assert_eq!(change.path, target);
    assert_eq!(change.before, None);
    assert_eq!(change.after, "one\ntwo\n");
    assert_eq!(
        exec_ok(&ctx, "read", json!({"path": "d/f.txt"}))
            .await
            .content,
        "d/f.txt#L1-2\n1:one\n2:two"
    );
    let edited = exec_ok(
        &ctx,
        "edit",
        json!({"path": "d/f.txt", "edits": [{"old_string": "two",
    "new_string": "2"}]}),
    )
    .await;
    let __a = &edited.content;
    let __b = &"edited d/f.txt — replaced 1 block(s) (+1 -1)";
    assert_eq!(__a, __b);
    let change = edited.change.expect("edit change");
    assert_eq!(change.path, target);
    assert_eq!(change.before.as_deref(), Some("one\ntwo\n"));
    assert_eq!(change.after, "one\n2\n");
    let __a0 = "write";
    let __t = exec_ok(&ctx, __a0, json!({"path": "d/f.txt", "content": "final\n"}));
    let overwrite = __t.await;
    assert!(overwrite.content.starts_with("Overwrote d/f.txt"));
    let change = overwrite.change.expect("overwrite change");
    assert_eq!(change.before.as_deref(), Some("one\n2\n"));
    assert_eq!(change.after, "final\n");
    let __a = &exec_ok(&ctx, "read", json!({"path": "."})).await.content;
    let __b = &"d/\n";
    assert_eq!(__a, __b);
}

#[test]
fn specs_list_excludes_process_tool() {
    let list = specs();
    let names: Vec<&str> = list.iter().map(|s| s.name).collect();
    assert!(
        !names.contains(&"process"),
        "removed process tool must stay out of specs(): {names:?}"
    );
    for required in [
        "read",
        "media_read",
        "write",
        "edit",
        "bash",
        "job_list",
        "job_status",
        "job_kill",
        "agent_prompt",
        "agent_steer",
        "agent_kill",
        "codemode",
    ] {
        assert!(
            names.contains(&required),
            "specs() missing {required}: {names:?}"
        );
    }
}
