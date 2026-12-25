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

const OMITTED: &str = "could not be resized below the inline image size limit";

const UNSUPPORTED: &str =
    "unsupported media type \u{2014} media_read supports images only (png, jpeg, gif, webp, bmp)";

#[tokio::test]
async fn tools_media_read_png_loads_image_block() {
    let tmp = TempDir::new("media-png");
    let ctx = tmp.ctx();
    let bytes = png_bytes(2, 1);
    std::fs::write(tmp.path().join("pic.png"), &bytes).unwrap();
    let out = execute("media_read", &json!({ "path": "pic.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(
        out.content,
        format!("[image/png image pic.png, {} bytes, 2x1]", bytes.len())
    );
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(
        out.images[0].data,
        crate::tools::files::image::base64(&bytes)
    );
}

#[tokio::test]
async fn tools_media_read_jpeg_gif_webp_passthrough() {
    let tmp = TempDir::new("media-formats");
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
        let out = execute("media_read", &json!({ "path": name }), &ctx).await;
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_eq!(
            out.content,
            format!("[{media_type} image {name}, {} bytes, {dims}]", bytes.len()),
            "{name}"
        );
        assert_eq!(out.images.len(), 1, "{name}: {}", out.content);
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
async fn tools_media_read_bmp_converts_to_png() {
    let tmp = TempDir::new("media-bmp");
    let ctx = tmp.ctx();
    let bytes = encoded(3, 2, ImageFormat::Bmp);
    std::fs::write(tmp.path().join("x.bmp"), &bytes).unwrap();
    let out = execute("media_read", &json!({ "path": "x.bmp" }), &ctx).await;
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
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(decoded_dims(&out.images[0].data), (3, 2));
}

#[tokio::test]
async fn tools_media_read_exif6_jpeg_rotated() {
    let tmp = TempDir::new("media-exif6");
    let ctx = tmp.ctx();
    // Stored 8x4 with orientation 6: displayed must be 4x8.
    let jpeg = with_exif_orientation(&encoded(8, 4, ImageFormat::Jpeg), 6);
    std::fs::write(tmp.path().join("exif.jpg"), &jpeg).unwrap();
    let out = execute("media_read", &json!({ "path": "exif.jpg" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains(", 4x8]"), "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert_eq!(out.images[0].media_type, "image/png");
    assert_eq!(decoded_dims(&out.images[0].data), (4, 8));
}

#[tokio::test]
async fn tools_media_read_truncated_png_is_error() {
    let tmp = TempDir::new("media-truncated-png");
    let ctx = tmp.ctx();
    let cases: Vec<Vec<u8>> = vec![png_bytes(2, 1)[..16].to_vec(), {
        let full = png_bytes(4, 4);
        full[..full.len() / 2].to_vec()
    }];
    for (i, bytes) in cases.iter().enumerate() {
        let name = format!("short{i}.png");
        std::fs::write(tmp.path().join(&name), bytes).unwrap();
        let out = execute("media_read", &json!({ "path": name }), &ctx).await;
        assert!(out.is_error, "{name}: {}", out.content);
        assert!(out.content.contains(OMITTED), "{name}: {}", out.content);
        assert_eq!(out.images, Vec::new(), "{name}");
    }
}

#[tokio::test]
async fn tools_media_read_raw_guard_is_error() {
    let tmp = TempDir::new("media-raw-guard");
    let ctx = tmp.ctx();
    let path = tmp.path().join("big.png");
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(&png_bytes(2, 1)).unwrap();
    f.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(f);
    let out = execute("media_read", &json!({ "path": "big.png" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains(OMITTED), "{}", out.content);
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_media_read_pixel_guard_is_error() {
    let tmp = TempDir::new("media-pixel-guard");
    let ctx = tmp.ctx();
    // Header claims 10000x10000 (100 MP > 40 MP guard): omit pre-decode.
    let mut bytes = png_bytes(2, 1);
    bytes[16..20].copy_from_slice(&10000u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&10000u32.to_be_bytes());
    std::fs::write(tmp.path().join("huge.png"), &bytes).unwrap();
    let out = execute("media_read", &json!({ "path": "huge.png" }), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains(OMITTED), "{}", out.content);
    assert_eq!(out.images, Vec::new());
}

#[tokio::test]
async fn tools_media_read_non_image_unsupported() {
    let tmp = TempDir::new("media-non-image");
    let ctx = tmp.ctx();
    let cases: [(&str, Vec<u8>); 3] = [
        ("doc.pdf", b"%PDF-1.4 fake".to_vec()),
        ("b.bin", vec![b'a', 0, b'b']),
        ("anim.png", {
            let mut bytes = png_bytes(4, 4);
            let mut actl: Vec<u8> = Vec::new();
            actl.extend_from_slice(&8u32.to_be_bytes());
            actl.extend_from_slice(b"acTL");
            actl.extend_from_slice(&2u32.to_be_bytes());
            actl.extend_from_slice(&0u32.to_be_bytes());
            actl.extend_from_slice(&[0u8; 4]);
            bytes.splice(33..33, actl);
            bytes
        }),
    ];
    for (name, bytes) in cases {
        std::fs::write(tmp.path().join(name), &bytes).unwrap();
        let out = execute("media_read", &json!({ "path": name }), &ctx).await;
        assert!(out.is_error, "{name}: {}", out.content);
        assert!(out.content.contains(UNSUPPORTED), "{name}: {}", out.content);
        assert!(out.content.contains(name), "{name}: {}", out.content);
        assert_eq!(out.images, Vec::new(), "{name}");
    }
}

#[tokio::test]
async fn tools_media_read_missing_file_and_dir() {
    let tmp = TempDir::new("media-missing");
    let ctx = tmp.ctx();
    let missing = execute("media_read", &json!({ "path": "nope.png" }), &ctx).await;
    assert!(missing.is_error, "{}", missing.content);
    assert!(
        missing.content.contains("cannot read nope.png"),
        "{}",
        missing.content
    );
    let dir = execute("media_read", &json!({ "path": "." }), &ctx).await;
    assert!(dir.is_error, "{}", dir.content);
    assert!(dir.content.contains(UNSUPPORTED), "{}", dir.content);
    let no_path = execute("media_read", &json!({}), &ctx).await;
    assert!(no_path.is_error);
    assert_eq!(no_path.content, "path is required");
}
