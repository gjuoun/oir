//! End-to-end checks for the `// __block.<name>` … `// __end__` syntax
//! through `execute`: the block file is written, the script sees
//! `blocks.<name>`, and duplicate declarations warn ahead of the output.
use super::{Limits, execute, no_tool_calls, unavailable_agent};
use tokio_util::sync::CancellationToken;
fn session_id(tag: &str) -> String {
    format!("blocks-{tag}-{}", std::process::id())
}
async fn run_block(session: &str, script: &str) -> crate::tools::ToolOutput {
    execute(
        script,
        session,
        "[]",
        &Limits::default(),
        &CancellationToken::new(),
        no_tool_calls(),
        unavailable_agent(),
    )
    .await
}
#[tokio::test]
async fn codemode_blocks_lift_file_and_expose_path() {
    let session = session_id("single");
    let dir = super::blocks::dir_for(&session);
    let _ = std::fs::remove_dir_all(&dir);
    let script = "// __block.note\nhello block\n// __end__\nreturn blocks.note.path;";
    let out = run_block(&session, script).await;
    assert!(!out.is_error, "{}", out.content);
    let last = out.content.lines().last().unwrap_or_default();
    let __c1 = last.strip_prefix("<log>");
    let path = __c1.and_then(|l| l.strip_suffix("</log>")).unwrap_or(last);
    assert_eq!(path, dir.join("note").to_string_lossy());
    let __a = std::fs::read_to_string(path).unwrap();
    assert_eq!(__a, "hello block", "block file content");
    let _ = std::fs::remove_dir_all(&dir);
    let session = session_id("dup");
    let dir = super::blocks::dir_for(&session);
    let _ = std::fs::remove_dir_all(&dir);
    let script = "// __block.note\nfirst\n// __end__\n// __block.note\nsecond\n// __end__\nreturn blocks.note.text;";
    let out = run_block(&session, script).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content
            .starts_with("[blocks] block \"note\" declared twice — later wins\n"),
        "{}",
        out.content
    );
    let __a = out.content.ends_with("<log>second</log>");
    assert!(__a, "{}", out.content);
    let __a = std::fs::read_to_string(dir.join("note")).unwrap();
    assert_eq!(__a, "second", "later block wins on disk");
    let _ = std::fs::remove_dir_all(&dir);
}
