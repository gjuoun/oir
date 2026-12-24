use super::*;

/// A png with a 2x1 IHDR: only the header matters to sniffing and dimensions.
fn png_2x1() -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    d.extend_from_slice(&[0u8; 8]);
    d.extend_from_slice(&2u32.to_be_bytes());
    d.extend_from_slice(&1u32.to_be_bytes());
    d
}

#[test]
fn dispatch_tool_result_payload_carries_images() {
    let dir = temp_dir("read-image");
    std::fs::write(dir.join("pic.png"), png_2x1()).expect("seed png");
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let out = execute_tool_use(
        "t1",
        "read",
        &json!({ "path": "pic.png" }),
        &gate,
        &tool_ctx(&dir),
        &[],
        &cancel,
    );
    assert!(!out.is_error, "read payload: {out:?}");
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    let images = payload["images"].as_array().expect("images array");
    assert_eq!(images.len(), 1);
    assert_eq!(images[0]["media_type"], "image/png");
    assert_eq!(images[0]["data"], "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB");
    assert_eq!(
        payload["content"],
        "[image/png image pic.png, 24 bytes, 2x1]"
    );
}

#[test]
fn dispatch_tool_result_without_images_keeps_old_shape() {
    let dir = temp_dir("read-text");
    std::fs::write(dir.join("a.txt"), "hello\n").expect("seed file");
    let gate = GateCtx::new(&dir, PermissionMode::Ask);
    let cancel = CancellationToken::new();
    let out = execute_tool_use(
        "t2",
        "read",
        &json!({ "path": "a.txt" }),
        &gate,
        &tool_ctx(&dir),
        &[],
        &cancel,
    );
    assert!(!out.is_error, "{out:?}");
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    // old events carry no images key, so payloads without images must not
    // grow one
    assert!(payload.get("images").is_none(), "{}", out.to_payload_json());
    assert_eq!(payload["content"], "     1\thello\n");
}
