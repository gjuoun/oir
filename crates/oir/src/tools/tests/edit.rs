use serde_json::json;

use super::super::execute;
use super::TempDir;

fn seed(tmp: &TempDir, name: &str, text: &str) {
    std::fs::write(tmp.path().join(name), text).expect("seed file");
}

fn read(tmp: &TempDir, name: &str) -> String {
    std::fs::read_to_string(tmp.path().join(name)).expect("read back")
}

#[tokio::test]
async fn edit_multiple_blocks_out_of_order() {
    let tmp = TempDir::new("edit-multi");
    seed(&tmp, "f.txt", "alpha\nbeta\ngamma\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({
            "path": "f.txt",
            "edits": [
                {"old_string": "gamma", "new_string": "G"},
                {"old_string": "alpha", "new_string": "A"}
            ]
        }),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, "edited f.txt — replaced 2 block(s) (+2 -2)");
    assert_eq!(read(&tmp, "f.txt"), "A\nbeta\nG\n");
    let change = out.change.expect("edit change");
    assert_eq!(change.before.as_deref(), Some("alpha\nbeta\ngamma\n"));
    assert_eq!(change.after, "A\nbeta\nG\n");
}

#[tokio::test]
async fn edit_zero_match_names_entry_and_summary() {
    let tmp = TempDir::new("edit-zero");
    seed(&tmp, "f.txt", "one\ntwo\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({
            "path": "f.txt",
            "edits": [
                {"old_string": "one", "new_string": "1"},
                {"old_string": "nope\nmore", "new_string": "x"}
            ]
        }),
        &ctx,
    )
    .await;
    assert!(out.is_error);
    assert!(out.content.contains("edit 2"), "{}", out.content);
    assert!(out.content.contains("not found"), "{}", out.content);
    assert!(out.content.contains("nope"), "{}", out.content);
    assert_eq!(read(&tmp, "f.txt"), "one\ntwo\n");
}

#[tokio::test]
async fn edit_multi_match_names_count() {
    let tmp = TempDir::new("edit-ambiguous");
    seed(&tmp, "f.txt", "x x x\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({"path": "f.txt", "edits": [{"old_string": "x", "new_string": "y"}]}),
        &ctx,
    )
    .await;
    assert!(out.is_error);
    assert!(out.content.contains("edit 1"), "{}", out.content);
    assert!(out.content.contains("matches 3 places"), "{}", out.content);
    assert_eq!(read(&tmp, "f.txt"), "x x x\n");
}

#[tokio::test]
async fn edit_overlapping_ranges_rejected() {
    let tmp = TempDir::new("edit-overlap");
    seed(&tmp, "f.txt", "abcdef\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({
            "path": "f.txt",
            "edits": [
                {"old_string": "abcd", "new_string": "X"},
                {"old_string": "cdef", "new_string": "Y"}
            ]
        }),
        &ctx,
    )
    .await;
    assert!(out.is_error);
    assert!(
        out.content.contains("edit 2 overlaps edit 1"),
        "{}",
        out.content
    );
    assert_eq!(read(&tmp, "f.txt"), "abcdef\n");
}

#[tokio::test]
async fn edit_empty_new_string_deletes() {
    let tmp = TempDir::new("edit-delete");
    seed(&tmp, "f.txt", "one\ntwo\nthree\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({"path": "f.txt", "edits": [{"old_string": "two\n", "new_string": ""}]}),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, "edited f.txt — replaced 1 block(s) (+0 -1)");
    assert_eq!(read(&tmp, "f.txt"), "one\nthree\n");
}

#[tokio::test]
async fn edit_noop_rejected() {
    let tmp = TempDir::new("edit-noop");
    seed(&tmp, "f.txt", "same\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({"path": "f.txt", "edits": [{"old_string": "same", "new_string": "same"}]}),
        &ctx,
    )
    .await;
    assert!(out.is_error);
    assert!(out.content.contains("identical"), "{}", out.content);
    assert_eq!(read(&tmp, "f.txt"), "same\n");
}

#[tokio::test]
async fn edit_is_atomic_when_later_entry_fails() {
    let tmp = TempDir::new("edit-atomic");
    seed(&tmp, "f.txt", "one\ntwo\n");
    let ctx = tmp.ctx();
    let out = execute(
        "edit",
        &json!({
            "path": "f.txt",
            "edits": [
                {"old_string": "one", "new_string": "1"},
                {"old_string": "zzz", "new_string": "x"}
            ]
        }),
        &ctx,
    )
    .await;
    assert!(out.is_error);
    assert!(out.content.contains("edit 2"), "{}", out.content);
    assert_eq!(read(&tmp, "f.txt"), "one\ntwo\n");
    assert!(out.change.is_none());
}

#[tokio::test]
async fn edit_requires_non_empty_edits() {
    let tmp = TempDir::new("edit-shape");
    seed(&tmp, "f.txt", "x\n");
    let ctx = tmp.ctx();
    let empty = execute("edit", &json!({"path": "f.txt", "edits": []}), &ctx).await;
    assert!(empty.is_error);
    assert!(
        empty.content.contains("must not be empty"),
        "{}",
        empty.content
    );
    let missing = execute("edit", &json!({"path": "f.txt"}), &ctx).await;
    assert!(missing.is_error);
    assert!(missing.content.contains("edits"), "{}", missing.content);
    let no_new = execute(
        "edit",
        &json!({"path": "f.txt", "edits": [{"old_string": "x"}]}),
        &ctx,
    )
    .await;
    assert!(no_new.is_error);
    assert!(no_new.content.contains("edit 1"), "{}", no_new.content);
    assert!(no_new.content.contains("new_string"), "{}", no_new.content);
}
