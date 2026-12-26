//! OIR-72 Step 4 resize-loop tests, split from read_image.rs for the
//! 300-line gate.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage};
use serde_json::json;

use super::super::execute;
use super::TempDir;

const MAX_B64: usize = 4 * 1024 * 1024 + 512 * 1024;

/// Deterministic LCG noise: incompressible, so PNG encodings stay huge.
fn noise_encoded(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
    let mut buf = RgbImage::new(w, h);
    let mut s: u32 = 0x1234_5678;
    for p in buf.pixels_mut() {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let b = s.to_be_bytes();
        *p = image::Rgb([b[1], b[2], b[3]]);
    }
    let img = DynamicImage::ImageRgb8(buf);
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn noise_png(w: u32, h: u32) -> Vec<u8> {
    noise_encoded(w, h, ImageFormat::Png)
}

#[tokio::test]
async fn tools_read_oversize_png_resized() {
    let tmp = TempDir::new("read-resize-big");
    let ctx = tmp.ctx();
    std::fs::write(tmp.path().join("big.png"), noise_png(3000, 200)).unwrap();
    let out = execute("media_read", &json!({ "path": "big.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert!(
        out.images[0].data.len() < MAX_B64,
        "b64 len {}",
        out.images[0].data.len()
    );
    assert_eq!(decoded_dims(&out.images[0].data), (2000, 133));
    assert!(
        out.content.contains("[Image: original 3000x200, displayed at 2000x133. Multiply coordinates by 1.50 to map to original image.]"),
        "{}",
        out.content
    );
}

#[tokio::test]
async fn tools_read_oversize_webp_resized() {
    let tmp = TempDir::new("read-resize-webp");
    let ctx = tmp.ctx();
    std::fs::write(
        tmp.path().join("big.webp"),
        noise_encoded(3000, 200, ImageFormat::WebP),
    )
    .unwrap();
    let out = execute("media_read", &json!({ "path": "big.webp" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert!(
        out.images[0].data.len() < MAX_B64,
        "b64 len {}",
        out.images[0].data.len()
    );
    assert_eq!(decoded_dims(&out.images[0].data), (2000, 133));
}

#[tokio::test]
async fn tools_read_base64_cap_same_dims_resized() {
    let tmp = TempDir::new("read-resize-cap");
    let ctx = tmp.ctx();
    // 1200x1000 noise: within dimension limits, but the PNG base64 is
    // over the 4.5 MiB cap, so the candidate loop must shrink the body.
    std::fs::write(tmp.path().join("cap.png"), noise_png(1200, 1000)).unwrap();
    let out = execute("media_read", &json!({ "path": "cap.png" }), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.images.len(), 1, "{}", out.content);
    assert!(
        out.images[0].data.len() < MAX_B64,
        "b64 len {}",
        out.images[0].data.len()
    );
    assert_eq!(decoded_dims(&out.images[0].data), (1200, 1000));
    assert!(
        out.content.contains("[Image: original 1200x1000, displayed at 1200x1000. Multiply coordinates by 1.00 to map to original image.]"),
        "{}",
        out.content
    );
}

fn b64_decode(s: &str) -> Vec<u8> {
    fn val(c: u8) -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    }
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut nbits: u32 = 0;
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        acc = (acc << 6) | val(c);
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push(u8::try_from((acc >> nbits) & 0xFF).unwrap_or(0));
            acc &= (1 << nbits) - 1;
        }
    }
    out
}

pub(super) fn decoded_dims(b64: &str) -> (u32, u32) {
    let bytes = b64_decode(b64);
    let img = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap();
    img.dimensions()
}
