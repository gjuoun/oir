use super::*;

/// A real encoded 2x1 png: sniffing and the decode pipeline (OIR-72)
/// need actual image bytes, not just a header.
#[cfg(feature = "image")]
fn png_2x1() -> Vec<u8> {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        2,
        1,
        image::Rgb([200, 30, 30]),
    ));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .expect("encode png");
    buf
}

#[cfg(feature = "image")]
#[tokio::test]
async fn dispatch_tool_result_payload_carries_images() {
    let dir = temp_dir("read-image");
    let bytes = png_2x1();
    std::fs::write(dir.join("pic.png"), &bytes).expect("seed png");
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
    )
    .await;
    assert!(!out.is_error, "read payload: {out:?}");
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    let images = payload["images"].as_array().expect("images array");
    assert_eq!(images.len(), 1);
    assert_eq!(images[0]["media_type"], "image/png");
    assert!(
        images[0]["data"]
            .as_str()
            .unwrap_or("")
            .starts_with("iVBORw0KGgo"),
        "data: {}",
        images[0]["data"]
    );
    assert_eq!(
        payload["content"].as_str(),
        Some(format!("[image/png image pic.png, {} bytes, 2x1]", bytes.len()).as_str())
    );
}

#[tokio::test]
async fn dispatch_tool_result_without_images_keeps_old_shape() {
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
    )
    .await;
    assert!(!out.is_error, "{out:?}");
    let payload: Value = serde_json::from_str(&out.to_payload_json()).expect("payload json");
    // old events carry no images key, so payloads without images must not
    // grow one
    assert!(payload.get("images").is_none(), "{}", out.to_payload_json());
    assert_eq!(payload["content"], "     1\thello\n");
}
