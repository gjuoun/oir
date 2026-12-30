use serde_json::json;

use super::super::execute;
use super::TempDir;

/// A real encoded 2x1 png: the sniff decision needs actual image bytes.
fn png_bytes() -> Vec<u8> {
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        1,
        image::Rgba([200, 30, 30, 255]),
    ));
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
        .unwrap();
    buf
}

#[tokio::test]
async fn tools_read_png_points_to_media_read() {
    let tmp = TempDir::new("read-png");
    let ctx = tmp.ctx();
    std::fs::write(tmp.path().join("pic.png"), png_bytes()).unwrap();
    let out = execute("read", &json!({ "path": "pic.png" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert_eq!(out.content, "pic.png is an image file; use media_read");
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_read_binary_and_bm_text_unchanged() {
    let tmp = TempDir::new("read-binary");
    let ctx = tmp.ctx();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    let out = execute("read", &json!({ "path": "b.bin" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content
            .contains("looks like a binary file (3 bytes); not shown"),
        "{}",
        out.content
    );
    std::fs::write(
        tmp.path().join("bm.txt"),
        "BMX bikes are fun, fast and loud\n",
    )
    .unwrap();
    let text = execute("read", &json!({ "path": "bm.txt" }), &ctx).await;
    assert!(!text.is_error, "{}", text.content);
    assert!(text.content.contains("BMX bikes"), "{}", text.content);
}

#[tokio::test]
async fn tools_read_jpeg_f7_is_binary() {
    let tmp = TempDir::new("read-jpeg-f7");
    let ctx = tmp.ctx();
    let bytes: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xF7, 0, 1, 2, 3];
    std::fs::write(tmp.path().join("x.jpg"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "x.jpg" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("looks like a binary file"),
        "{}",
        out.content
    );
}
