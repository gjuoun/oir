//! End-to-end checks for the `// __block.<name>` … `// __end__` syntax
//! through `execute`: the block file is written, the script sees
//! `blocks.<name>`, and duplicate declarations warn ahead of the output.

use tokio_util::sync::CancellationToken;

use super::{Limits, blocks, execute, no_tool_calls, unavailable_agent};

fn session(tag: &str) -> String {
    format!("blocks-{tag}-{}", std::process::id())
}

#[tokio::test]
async fn codemode_blocks_lift_file_and_expose_path() {
    let session = session("single");
    let dir = blocks::dir_for(&session);
    let _ = std::fs::remove_dir_all(&dir);
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let script = "// __block.note\nhello block\n// __end__\nreturn blocks.note.path;";
    let out = execute(
        script,
        &session,
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    let last = out.content.lines().last().unwrap_or_default();
    let path = last
        .strip_prefix("<log>")
        .and_then(|l| l.strip_suffix("</log>"))
        .unwrap_or(last);
    assert_eq!(path, dir.join("note").to_string_lossy());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "hello block",
        "block file content"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn codemode_blocks_duplicate_name_warns_before_output() {
    let session = session("dup");
    let dir = blocks::dir_for(&session);
    let _ = std::fs::remove_dir_all(&dir);
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let script = "// __block.note\nfirst\n// __end__\n// __block.note\nsecond\n// __end__\nreturn blocks.note.text;";
    let out = execute(
        script,
        &session,
        "[]",
        &limits,
        &cancel,
        no_tool_calls(),
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content
            .starts_with("[blocks] block \"note\" declared twice — later wins\n"),
        "{}",
        out.content
    );
    assert!(
        out.content.ends_with("<log>second</log>"),
        "{}",
        out.content
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("note")).unwrap(),
        "second",
        "later block wins on disk"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
