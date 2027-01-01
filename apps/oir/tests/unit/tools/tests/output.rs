use super::super::output::spill_if_needed;
use super::super::{MAX_OUTPUT, ToolOutput};
use super::{TempDir, assert_contains_all, spilled_path};
fn take_spilled(content: &str) -> std::path::PathBuf {
    let path = spilled_path(content);
    let _ = std::fs::remove_file(&path);
    path
}
#[test]
fn tools_spill_policies_and_hints() {
    let tmp = TempDir::new("spill-all");
    let ctx = tmp.ctx();
    // write/edit are uncapped.
    let huge = "x".repeat(MAX_OUTPUT * 2);
    for tool in ["write", "edit"] {
        let out = spill_if_needed(tool, ToolOutput::ok(huge.clone()), &ctx);
        assert_eq!(out.content, huge, "{tool} must not be capped");
        let __a = !out.content.contains("The full output is saved at");
        assert!(__a, "{tool}");
    }
    // mcp result uses the file policy and names the tool in the spill path.
    let out = spill_if_needed(
        "mcp__web__fetch",
        ToolOutput::ok("y".repeat(MAX_OUTPUT + 1)),
        &ctx,
    );
    assert!(out.content.len() < MAX_OUTPUT, "len {}", out.content.len());
    assert_contains_all(
        &out.content,
        &["The full output is saved at", "read (start_line/end_line)"],
    );
    let saved = take_spilled(&out.content);
    assert!(saved.to_string_lossy().contains("mcp__web__fetch"));
    // Progressive hints per tool.
    for (tool, ch, needles) in [
        ("bash", "b", &["grep", "sed -n"][..]),
        ("codemode", "c", &["read (start_line/end_line)"][..]),
    ] {
        let out = spill_if_needed(tool, ToolOutput::ok(ch.repeat(MAX_OUTPUT + 1)), &ctx);
        let __a = out.content.len() < MAX_OUTPUT;
        assert!(__a, "{tool}: len {}", out.content.len());
        assert_contains_all(&out.content, needles);
        take_spilled(&out.content);
    }
}
