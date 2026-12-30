use super::ev;
use crate::kernel::context::transcript;
use crate::kernel::types::kind;

#[test]
fn context_compaction_transcript_drops_images_with_tool_result() {
    // The condensed transcript is text-only: a tool_result's images go with
    // the tool result details compaction drops.
    let events = vec![ev(
        kind::TOOL_RESULT,
        r#"{"tool_use_id":"t1","name":"read","content":"[image/png image pic.png, 24 bytes, 2x1]","is_error":false,"images":[{"media_type":"image/png","data":"iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]}"#,
        0,
        0,
    )];
    let t = transcript(&events, "", 4000);
    assert!(t.contains("[image/png image pic.png"), "{t}");
    assert!(
        !t.contains("iVBORw0KGgo"),
        "images must go with the dropped tool result: {t}"
    );
}
