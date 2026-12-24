//! Real-binary e2e for OIR-72 image reads: the mock completions server
//! answers request 1 with a read tool_call; request 2 (carrying the
//! tool_result) must carry the processed image per pi semantics.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage};
use serde_json::json;

use super::mock::{MockServer, TempTree, completions_text, completions_tool_call, run_oir};

const MAX_B64: usize = 4 * 1024 * 1024 + 512 * 1024;

fn noise_png(w: u32, h: u32) -> Vec<u8> {
    let mut buf = RgbImage::new(w, h);
    let mut s: u32 = 0x1234_5678;
    for p in buf.pixels_mut() {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let b = s.to_be_bytes();
        *p = image::Rgb([b[1], b[2], b[3]]);
    }
    let img = DynamicImage::ImageRgb8(buf);
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn solid_png(w: u32, h: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30])));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn solid_bmp(w: u32, h: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30])));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Bmp).unwrap();
    out.into_inner()
}

/// Run one read through the real binary; return the second request body.
fn read_second_body(tree: &TempTree, file: &str) -> String {
    let file = file.to_string();
    let server = MockServer::start(move |n, _, _| {
        if n == 1 {
            completions_tool_call("call_img", "read", &json!({"path": file}))
        } else {
            completions_text("done")
        }
    });
    let out = run_oir(
        tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let requests = server.requests();
    assert!(
        requests.len() >= 2,
        "expected >=2 requests, got {}",
        requests.len()
    );
    requests[1].body.clone()
}

/// Extract (media_type, base64) from the data URL in a completions body.
fn extract_image(body: &str) -> (String, String) {
    let start = body.find("data:image/").expect("image data URL in body");
    let rest = &body[start..];
    let media_end = rest.find(";base64,").expect("base64 marker");
    let media = rest["data:".len()..media_end].to_string();
    let b64_start = media_end + ";base64,".len();
    let b64_end = rest[b64_start..].find('"').expect("closing quote") + b64_start;
    (media, rest[b64_start..b64_end].to_string())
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

fn decoded_dims(b64: &str) -> (u32, u32) {
    let bytes = b64_decode(b64);
    let img = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .decode()
        .unwrap();
    img.dimensions()
}

#[test]
fn config_bind_read_image_e2e_big_png_resized() {
    let tree = TempTree::new("read-image-big");
    std::fs::write(tree.work().join("big.png"), noise_png(3000, 3000)).unwrap();
    let body = read_second_body(&tree, "big.png");
    let (_media, b64) = extract_image(&body);
    assert!(b64.len() < MAX_B64, "b64 len {}", b64.len());
    let (w, h) = decoded_dims(&b64);
    assert!(w <= 2000 && h <= 2000, "dims {w}x{h}");
    let scale = 3000.0 / f64::from(w);
    let hint = format!(
        "[Image: original 3000x3000, displayed at {w}x{h}. Multiply coordinates by {scale:.2} to map to original image.]"
    );
    assert!(body.contains(&hint), "hint {hint} in body");
}

#[test]
fn config_bind_read_image_e2e_bmp_converted() {
    let tree = TempTree::new("read-image-bmp");
    std::fs::write(tree.work().join("x.bmp"), solid_bmp(3, 2)).unwrap();
    let body = read_second_body(&tree, "x.bmp");
    let (media, b64) = extract_image(&body);
    assert_eq!(media, "image/png");
    assert_eq!(decoded_dims(&b64), (3, 2));
    assert!(
        body.contains("[Image converted from image/bmp to image/png.]"),
        "body: {body}"
    );
}

#[test]
fn config_bind_read_image_e2e_tiny_png_passthrough() {
    let tree = TempTree::new("read-image-tiny");
    let bytes = solid_png(4, 3);
    std::fs::write(tree.work().join("tiny.png"), &bytes).unwrap();
    let body = read_second_body(&tree, "tiny.png");
    let (media, b64) = extract_image(&body);
    assert_eq!(media, "image/png");
    assert_eq!(b64_decode(&b64), bytes);
}
