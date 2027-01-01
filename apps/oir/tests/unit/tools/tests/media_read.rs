use super::super::execute;
use super::{TempDir, decoded_dims, encoded, exec, png_bytes};
use image::ImageFormat;
use serde_json::json;
use std::io::Write;
/// Splice a minimal EXIF APP1 segment (orientation tag) after SOI.
fn with_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    // TIFF header: II, 42, offset 8, one entry (tag 0x0112 = orientation, SHORT, count 1).
    let mut tiff = b"II\x2a\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00".to_vec();
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0u8; 6]);
    let mut app1 = b"Exif\0\0".to_vec();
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
fn dims_parse(dims: &str) -> (u32, u32) {
    let (w, h) = dims.split_once('x').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}
async fn media(tmp: &TempDir, name: &str) -> super::ToolOutput {
    exec(&tmp.ctx(), "media_read", json!({"path": name})).await
}
#[tokio::test]
async fn tools_media_read_passthrough_formats() {
    let tmp = TempDir::new("media-formats");
    // (file, bytes, media_type, dims, assert data == base64(bytes))
    let png = png_bytes(2, 1);
    let __t2 = encoded(32, 16, ImageFormat::Jpeg);
    let __t1 = encoded(5, 7, ImageFormat::Gif);
    let __t0 = encoded(8, 6, ImageFormat::WebP);
    let cases: &[(&str, Vec<u8>, &str, &str, bool)] = &[
        ("pic.png", png.clone(), "image/png", "2x1", true),
        ("x.jpg", __t2, "image/jpeg", "32x16", false),
        ("x.gif", __t1, "image/gif", "5x7", false),
        ("x.webp", __t0, "image/webp", "8x6", false),
    ];
    for (name, bytes, media_type, dims, check_data) in cases {
        std::fs::write(tmp.path().join(name), bytes).unwrap();
        let out = media(&tmp, name).await;
        assert!(!out.is_error, "{name}: {}", out.content);
        let __a = &out.content;
        let __b = &format!("[{media_type} image {name}, {} bytes, {dims}]", bytes.len());
        assert_eq!(__a, __b, "{name}");
        assert_eq!(out.images.len(), 1, "{name}: {}", out.content);
        assert_eq!(out.images[0].media_type, *media_type, "{name}");
        if *check_data {
            let __a = &out.images[0].data;
            let __b = &crate::tools::files::image::base64(bytes);
            assert_eq!(__a, __b, "{name}");
        } else {
            let __a = decoded_dims(&out.images[0].data);
            assert_eq!(__a, dims_parse(dims), "{name}");
        }
    }
}
#[allow(clippy::type_complexity)]
#[tokio::test]
async fn tools_media_read_bmp_and_exif_converted() {
    let bmp = encoded(3, 2, ImageFormat::Bmp);
    let exif = with_exif_orientation(&encoded(8, 4, ImageFormat::Jpeg), 6);
    let __t1 = &["bytes, 3x2]\n[Image converted from image/bmp to image/png.]"];
    let __t2 = "bmp-converts-to-png";
    let __t0 = "exif6-jpeg-rotated";
    let cases: &[(&str, &str, Vec<u8>, &str, (u32, u32), &[&str])] = &[
        (__t2, "x.bmp", bmp, "image/png", (3, 2), __t1),
        (__t0, "exif.jpg", exif, "image/png", (4, 8), &[", 4x8]"]),
    ];
    for (name, file, bytes, media_type, dims, needles) in cases {
        let tmp = TempDir::new(name);
        std::fs::write(tmp.path().join(file), bytes).unwrap();
        let out = media(&tmp, file).await;
        assert!(!out.is_error, "{name}: {}", out.content);
        if *name == "bmp-converts-to-png" {
            let __a = out.content.starts_with("[image/png image x.bmp, ");
            assert!(__a, "{name}: {}", out.content);
        }
        super::assert_contains_all(&out.content, needles);
        assert_eq!(out.images.len(), 1, "{name}: {}", out.content);
        assert_eq!(out.images[0].media_type, *media_type, "{name}");
        assert_eq!(decoded_dims(&out.images[0].data), *dims, "{name}");
    }
}
#[tokio::test]
async fn tools_media_read_error_cases() {
    let mut huge = png_bytes(2, 1);
    huge[16..20].copy_from_slice(&10000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&10000u32.to_be_bytes());
    let mut animated = png_bytes(4, 4);
    let mut actl: Vec<u8> = Vec::new();
    actl.extend_from_slice(&8u32.to_be_bytes());
    actl.extend_from_slice(b"acTL");
    actl.extend_from_slice(&2u32.to_be_bytes());
    actl.extend_from_slice(&0u32.to_be_bytes());
    actl.extend_from_slice(&[0u8; 4]);
    animated.splice(33..33, actl);
    // (case, file, bytes if written, required needle, needle is the file name too)
    let __t4 = Some(png_bytes(2, 1)[..16].to_vec());
    let __t3 = Some({
        let full = png_bytes(4, 4);
        full[..full.len() / 2].to_vec()
    });
    let __t2 = Some(b"%PDF-1.4 fake".to_vec());
    let __t1 = Some(vec![b'a', 0, b'b']);
    let __t0 = "non-image-animated";
    let cases: &[(&str, &str, Option<Vec<u8>>, &str)] = &[
        ("truncated16", "short0.png", __t4, OMITTED),
        ("truncated-half", "short1.png", __t3, OMITTED),
        ("pixel-guard", "huge.png", Some(huge), OMITTED),
        ("non-image-pdf", "doc.pdf", __t2, UNSUPPORTED),
        ("non-image-bin", "b.bin", __t1, UNSUPPORTED),
        (__t0, "anim.png", Some(animated), UNSUPPORTED),
        ("missing-file", "nope.png", None, "cannot read nope.png"),
        ("is-dir", ".", None, UNSUPPORTED),
    ];
    for (name, file, bytes, needle) in cases {
        let tmp = TempDir::new(name);
        if let Some(bytes) = bytes {
            std::fs::write(tmp.path().join(file), bytes).unwrap();
        }
        let out = media(&tmp, file).await;
        assert!(out.is_error, "{name}: {}", out.content);
        assert!(out.content.contains(needle), "{name}: {}", out.content);
        assert_eq!(out.images, Vec::new(), "{name}");
        if *needle == UNSUPPORTED && *file != "." {
            assert!(out.content.contains(*file), "{name}: {}", out.content);
        }
    }
    // Raw-size guard: sparse file over 32 MiB.
    let tmp = TempDir::new("media-raw-guard");
    let path = tmp.path().join("big.png");
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(&png_bytes(2, 1)).unwrap();
    f.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(f);
    let out = media(&tmp, "big.png").await;
    assert!(out.is_error, "raw-guard: {}", out.content);
    assert!(out.content.contains(OMITTED), "raw-guard: {}", out.content);
    assert_eq!(out.images, Vec::new(), "raw-guard");
    // Missing path argument.
    let no_path = execute("media_read", &json!({}), &tmp.ctx()).await;
    assert!(no_path.is_error);
    assert_eq!(no_path.content, "path is required");
}
