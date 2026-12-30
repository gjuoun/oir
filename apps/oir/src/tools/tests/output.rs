use std::path::PathBuf;

use super::super::output::spill_if_needed;
use super::super::{MAX_OUTPUT, ToolOutput};
use super::TempDir;

const MARKER: &str = "The full output is saved at ";

/// Extracts the spilled file path from the note and deletes it, so a test
/// does not leave files behind in the shared spill dir.
fn take_spilled(content: &str) -> PathBuf {
    let start = content.find(MARKER).expect("spill note") + MARKER.len();
    let rest = &content[start..];
    let end = rest.find(';').expect("path terminator");
    let path = PathBuf::from(&rest[..end]);
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn tools_spill_write_edit_are_uncapped() {
    let tmp = TempDir::new("spill-unbounded");
    let ctx = tmp.ctx();
    let huge = "x".repeat(MAX_OUTPUT * 2);
    for tool in ["write", "edit"] {
        let out = spill_if_needed(tool, ToolOutput::ok(huge.clone()), &ctx);
        assert_eq!(out.content, huge, "{tool} must not be capped");
        assert!(!out.content.contains(MARKER));
    }
}

#[test]
fn tools_spill_mcp_result_uses_file_policy() {
    let tmp = TempDir::new("spill-mcp");
    let ctx = tmp.ctx();
    let out = spill_if_needed(
        "mcp__web__fetch",
        ToolOutput::ok("y".repeat(MAX_OUTPUT + 1)),
        &ctx,
    );
    assert!(out.content.len() < MAX_OUTPUT, "len {}", out.content.len());
    assert!(out.content.contains(MARKER));
    assert!(
        out.content.contains("read (start_line/end_line)"),
        "{}",
        out.content
    );
    let saved = take_spilled(&out.content);
    assert!(saved.to_string_lossy().contains("mcp__web__fetch"));
}

#[test]
fn tools_spill_hints_are_progressive() {
    let tmp = TempDir::new("spill-hints");
    let ctx = tmp.ctx();
    let bash = spill_if_needed("bash", ToolOutput::ok("b".repeat(MAX_OUTPUT + 1)), &ctx);
    assert!(bash.content.contains("grep"), "{}", bash.content);
    assert!(bash.content.contains("sed -n"), "{}", bash.content);
    take_spilled(&bash.content);

    let codemode = spill_if_needed("codemode", ToolOutput::ok("c".repeat(MAX_OUTPUT + 1)), &ctx);
    assert!(
        codemode.content.len() < MAX_OUTPUT,
        "len {}",
        codemode.content.len()
    );
    assert!(
        codemode.content.contains("read (start_line/end_line)"),
        "{}",
        codemode.content
    );
    take_spilled(&codemode.content);
}
