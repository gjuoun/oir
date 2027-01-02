use super::{TempDir, spilled_path};
use crate::kernel::retain::{self, RETAIN_THRESHOLD, RetainCtx};
use crate::tools::{MAX_OUTPUT, ToolCtx, ToolOutput, spill_if_needed};
use serde_json::json;

fn retained_files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |it| {
        it.filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with("retained-"))
            .count()
    })
}

#[tokio::test]
async fn tools_spill_over_cap_passes_projection_unchanged() {
    let tmp = TempDir::new("retain-pass");
    let data = tmp.path().join("data");
    let ctx = ToolCtx {
        cwd: tmp.path().to_path_buf(),
        data_dir: Some(data.clone()),
        session: Some("sess-1".to_owned()),
        bash_timeout_ms: None,
    };
    let mut original = String::new();
    for i in 0..1500 {
        original.push_str(&format!(
            "row {i:05} abcdefghijklmnopqrstuvwxyz0123456789\n"
        ));
    }
    assert!(original.len() > MAX_OUTPUT, "len {}", original.len());
    let out = spill_if_needed("bash", ToolOutput::ok(original.clone()), &ctx);
    assert!(
        out.content.len() <= RETAIN_THRESHOLD && out.content.len() < 3_700,
        "spill preview len {}",
        out.content.len()
    );
    assert!(out.content.contains("[… "), "preview marker");
    assert!(out.content.contains("The full output is saved at "));
    assert!(out.content.contains("grep"));
    let spilled = spilled_path(&out.content);
    assert!(spilled.exists(), "spill file {}", spilled.display());
    assert_eq!(
        std::fs::read_to_string(&spilled).expect("spill readable"),
        original
    );
    let rctx = RetainCtx::from(&ctx);
    let tool_dir = data.join("tool-output").join("sess-1");
    let before = retained_files(&tool_dir);
    let projected = retain::project("bash", &out.content, 77, Some(&rctx));
    assert_eq!(projected, out.content, "projection pass-through");
    assert_eq!(retained_files(&tool_dir), before, "no second retained file");
    assert_eq!(
        retain::projected_len("bash", &out.content, 77, Some(&rctx)),
        out.content.len()
    );
    let read_ctx = ToolCtx {
        cwd: tmp.path().to_path_buf(),
        ..ToolCtx::default()
    };
    let p = spilled.to_string_lossy().into_owned();
    let head = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 1, "end_line": 2}),
        &read_ctx,
    )
    .await;
    assert!(head.content.contains("row 00000"), "{}", head.content);
    let mid = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 750, "end_line": 750}),
        &read_ctx,
    )
    .await;
    assert!(mid.content.contains("row 00749"), "{}", mid.content);
    let tail = crate::tools::execute(
        "read",
        &json!({"path": p, "start_line": 1499, "end_line": 1500}),
        &read_ctx,
    )
    .await;
    assert!(tail.content.contains("row 01499"), "{}", tail.content);
    let big = "d".repeat(60_000);
    let other = ToolCtx {
        cwd: tmp.path().to_path_buf(),
        data_dir: Some(data.clone()),
        session: Some("sess-2".to_owned()),
        bash_timeout_ms: None,
    };
    let orctx = RetainCtx::from(&other);
    let direct = retain::project("bash", &big, 88, Some(&orctx));
    assert!(direct.len() <= RETAIN_THRESHOLD, "len {}", direct.len());
    let retained = spilled_path(&direct);
    assert!(retained.exists());
    assert_eq!(
        std::fs::read_to_string(&retained).expect("retained readable"),
        big
    );
}
