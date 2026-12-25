use std::io::{Cursor, Write};

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use serde_json::json;

use super::super::execute;
use super::TempDir;
use super::read_image_resize::decoded_dims;

/// A solid-color image encoded for real: the decode pipeline (OIR-72)
/// cannot consume header-only fakes.
fn encoded(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, Rgba([200, 30, 30, 255])));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, format).unwrap();
    buf.into_inner()
}

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    encoded(w, h, ImageFormat::Png)
}

/// Splice a minimal EXIF APP1 segment (orientation tag) after SOI.
fn with_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&0u16.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let mut app1 = Vec::new();
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&tiff);
    let seg_len = u16::try_from(app1.len() + 2).unwrap_or(0);
    let mut out = Vec::new();
    out.extend_from_slice(&jpeg[..2]);
    out.push(0xFF);
    out.push(0xE1);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&jpeg[2..]);
    out
}

const OMIT_RESIZED: &str = "Read image file [image/png]\n[Image omitted: could not be resized below the inline image size limit.]";

#[tokio::test]
async fn tools_read_png_returns_image_block() {
    let tmp = TempDir::new("read-png");
    let ctx = tmp.ctx();
    let bytes = png_bytes(2, 1);
    std::fs::write(tmp.path().join("pic.png"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "pic.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        out.content,
        format!("[image/png image pic.png, {} bytes, 2x1]", bytes.len())
    );
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(
        out.images[0].data,
        crate::tools::files::image::base64(&bytes)
    );
}

#[tokio::test]
async fn tools_read_jpeg_gif_webp_passthrough() {
    let tmp = TempDir::new("read-formats");
    let ctx = tmp.ctx();
    let cases = [
        (
            "x.jpg",
            encoded(32, 16, ImageFormat::Jpeg),
            "image/jpeg",
            "32x16",
        ),
        ("x.gif", encoded(5, 7, ImageFormat::Gif), "image/gif", "5x7"),
        (
            "x.webp",
            encoded(8, 6, ImageFormat::WebP),
            "image/webp",
            "8x6",
        ),
    ];
    for (name, bytes, media_type, dims) in cases {
        std::fs::write(tmp.path().join(name), &bytes).unwrap();
        let out = execute("read", &json!({ "path": name }), &ctx).await;
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_eq!(
            out.content,
            format!("[{media_type} image {name}, {} bytes, {dims}]", bytes.len())
        );
        assert_eq!(out.images.len(), 1, "{name}");
        assert_eq!(out.images[0].media_type, media_type, "{name}");
        assert_eq!(
            decoded_dims(&out.images[0].data),
            dims_parse(dims),
            "{name}"
        );
    }
}

fn dims_parse(dims: &str) -> (u32, u32) {
    let (w, h) = dims.split_once('x').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}

#[tokio::test]
async fn tools_read_bmp_converts_to_png() {
    let tmp = TempDir::new("read-bmp");
    let ctx = tmp.ctx();
    let bytes = encoded(3, 2, ImageFormat::Bmp);
    std::fs::write(tmp.path().join("x.bmp"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "x.bmp" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.starts_with("[image/png image x.bmp, "),
        "{}",
        out.content
    );
    assert!(
        out.content
            .contains("bytes, 3x2]\n[Image converted from image/bmp to image/png.]"),
        "{}",
        out.content
    );
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(decoded_dims(&out.images[0].data), (3, 2));
}

#[tokio::test]
async fn tools_read_exif6_jpeg_rotated() {
    let tmp = TempDir::new("read-exif6");
    let ctx = tmp.ctx();
    // Stored 8x4 with orientation 6: displayed must be 4x8.
    let jpeg = with_exif_orientation(&encoded(8, 4, ImageFormat::Jpeg), 6);
    std::fs::write(tmp.path().join("exif.jpg"), &jpeg).unwrap();
    let out = execute("read", &json!({ "path": "exif.jpg" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains(", 4x8]"), "{}", out.content);
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(decoded_dims(&out.images[0].data), (4, 8));
}

#[tokio::test]
async fn tools_read_truncated_png_omitted() {
    let tmp = TempDir::new("read-truncated-png");
    let ctx = tmp.ctx();
    // Valid signature + IHDR type, broken body: decode fails -> omit.
    let cases: Vec<Vec<u8>> = vec![png_bytes(2, 1)[..16].to_vec(), {
        let full = png_bytes(4, 4);
        full[..full.len() / 2].to_vec()
    }];
    for (i, bytes) in cases.iter().enumerate() {
        let name = format!("short{i}.png");
        std::fs::write(tmp.path().join(&name), bytes).unwrap();
        let out = execute("read", &json!({ "path": name }), &ctx).await;
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_eq!(out.content, OMIT_RESIZED, "{name}");
        assert_eq!(out.images, Vec::new(), "{name}");
    }
}

#[tokio::test]
async fn tools_read_raw_guard_omitted() {
    let tmp = TempDir::new("read-raw-guard");
    let ctx = tmp.ctx();
    let path = tmp.path().join("big.png");
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(&png_bytes(2, 1)).unwrap();
    f.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(f);
    let out = execute("read", &json!({ "path": "big.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, OMIT_RESIZED);
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_read_pixel_guard_omitted() {
    let tmp = TempDir::new("read-pixel-guard");
    let ctx = tmp.ctx();
    // Header claims 10000x10000 (100 MP > 40 MP guard): omit pre-decode.
    let mut bytes = png_bytes(2, 1);
    bytes[16..20].copy_from_slice(&10000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&10000u32.to_be_bytes());
    std::fs::write(tmp.path().join("huge.png"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "huge.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, OMIT_RESIZED);
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_read_animated_png_is_binary() {
    let tmp = TempDir::new("read-animated-png");
    let ctx = tmp.ctx();
    let mut bytes = png_bytes(4, 4);
    let mut actl: Vec<u8> = Vec::new();
    actl.extend_from_slice(&8u32.to_be_bytes());
    actl.extend_from_slice(b"acTL");
    actl.extend_from_slice(&2u32.to_be_bytes());
    actl.extend_from_slice(&0u32.to_be_bytes());
    actl.extend_from_slice(&[0u8; 4]);
    bytes.splice(33..33, actl);
    std::fs::write(tmp.path().join("anim.png"), &bytes).unwrap();
    let out = execute("read", &json!({ "path": "anim.png" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("looks like a binary file"),
        "{}",
        out.content
    );
    assert_eq!(out.images, Vec::new());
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
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_read_binary_non_image_rejected() {
    let tmp = TempDir::new("read-binary");
    let ctx = tmp.ctx();
    std::fs::write(tmp.path().join("b.bin"), [b'a', 0, b'b']).unwrap();
    let out = execute("read", &json!({ "path": "b.bin" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("looks like a binary file"),
        "{}",
        out.content
    );
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_read_text_starting_with_bm_is_text() {
    let tmp = TempDir::new("read-bm");
    let ctx = tmp.ctx();
    std::fs::write(
        tmp.path().join("bm.txt"),
        "BMX bikes are fun, fast and loud\n",
    )
    .unwrap();
    let out = execute("read", &json!({ "path": "bm.txt" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("BMX bikes"), "{}", out.content);
    assert_eq!(out.images, Vec::new());
}
