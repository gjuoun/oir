//! Real-binary e2e for OIR-108 media_read: the mock completions server
//! answers request 1 with a codemode tool_call running tools.media_read;
//! request 2 is media_read's own model request and must carry the image
//! plus the query; request 3 carries the answer as the codemode tool result.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage};
use serde_json::json;

use super::mock::{
    MockServer, TempTree, completions_text, completions_tool_call, run_oir, system_text,
};

const MAX_B64: usize = 4 * 1024 * 1024 + 512 * 1024;

const ANSWER: &str = "a red image";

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

/// Run one media_read through the real binary; returns (bodies, stdout).
fn media_read_run(tree: &TempTree, file: &str, query: Option<&str>) -> (Vec<String>, String) {
    let mut call = json!({ "path": file });
    if let Some(q) = query {
        call["query"] = json!(q);
    }
    let script = format!(
        "return await tools.media_read({});",
        serde_json::to_string(&call).unwrap()
    );
    let answer = ANSWER.to_string();
    let server = MockServer::start(move |n, _, _| match n {
        1 => completions_tool_call("call_img", "codemode", &json!({"code": script})),
        2 => completions_text(&answer),
        _ => completions_text("done"),
    });
    let out = run_oir(
        tree,
        &tree.work(),
        &server,
        &["-p", "hi", "--output-format", "json"],
    );
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let requests = server.requests();
    let bodies: Vec<String> = requests.iter().map(|r| r.body.clone()).collect();
    (bodies, out.stdout)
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
fn config_bind_media_read_e2e_big_png_resized() {
    let tree = TempTree::new("media-read-big");
    std::fs::write(tree.work().join("big.png"), noise_png(3000, 3000)).unwrap();
    let (bodies, _) = media_read_run(&tree, "big.png", Some("What is in this image?"));
    assert!(
        bodies.len() >= 3,
        "outer + media request + outer: {}",
        bodies.len()
    );
    let (media, b64) = extract_image(&bodies[1]);
    assert!(
        media == "image/png" || media == "image/jpeg",
        "resized candidate media {media}"
    );
    assert!(b64.len() < MAX_B64, "b64 len {}", b64.len());
    let (w, h) = decoded_dims(&b64);
    assert!(w <= 2000 && h <= 2000, "dims {w}x{h}");
    assert!(
        bodies[1].contains("What is in this image?"),
        "query in media request: {}",
        &bodies[1][..bodies[1].len().min(400)]
    );
}

#[test]
fn config_bind_media_read_e2e_bmp_converted() {
    let tree = TempTree::new("media-read-bmp");
    std::fs::write(tree.work().join("x.bmp"), solid_bmp(3, 2)).unwrap();
    let (bodies, _) = media_read_run(&tree, "x.bmp", None);
    assert!(
        bodies.len() >= 3,
        "outer + media request + outer: {}",
        bodies.len()
    );
    let (media, b64) = extract_image(&bodies[1]);
    assert_eq!(media, "image/png");
    assert_eq!(decoded_dims(&b64), (3, 2));
    assert!(
        bodies[1].contains("Describe this image."),
        "default query in media request"
    );
}

#[test]
fn config_bind_media_read_e2e_tiny_png_passthrough() {
    let tree = TempTree::new("media-read-tiny");
    let bytes = solid_png(4, 3);
    std::fs::write(tree.work().join("tiny.png"), &bytes).unwrap();
    let (bodies, _) = media_read_run(&tree, "tiny.png", None);
    assert!(
        bodies.len() >= 3,
        "outer + media request + outer: {}",
        bodies.len()
    );
    let (media, b64) = extract_image(&bodies[1]);
    assert_eq!(media, "image/png");
    assert_eq!(b64_decode(&b64), bytes);
}

#[test]
fn config_bind_media_read_e2e_answer_reaches_parent_request() {
    let tree = TempTree::new("media-read-answer");
    std::fs::write(tree.work().join("pic.png"), solid_png(2, 1)).unwrap();
    let (bodies, _) = media_read_run(&tree, "pic.png", None);
    assert!(
        bodies.len() >= 3,
        "outer + media request + outer: {}",
        bodies.len()
    );
    assert!(
        bodies[2].contains(ANSWER),
        "parent request carries the media_read answer as the tool result"
    );
    assert!(
        !bodies[2].contains("data:image/"),
        "no image data reaches the parent request: {}",
        &bodies[2][..bodies[2].len().min(400)]
    );
}

#[test]
fn config_bind_media_read_e2e_configured_model_and_text_only_error() {
    let tree = TempTree::new("media-read-config");
    std::fs::write(tree.work().join("pic.png"), solid_png(2, 1)).unwrap();
    let cfg = json!({
        "model": "group/flash",
        "media_read": {"image": "vision"},
        "providers": {
            "magpie": {"api": "openai-compatible", "base_url": "http://placeholder", "api_key": "k"}
        },
        "models": {
            "group/flash": {"provider": "magpie", "input": ["text", "image"]},
            "vision": {"provider": "magpie", "input": ["text", "image"]},
            "textonly": {"provider": "magpie"}
        }
    });
    tree.write("cfg/config.json", &cfg.to_string());
    let (bodies, _) = media_read_run(&tree, "pic.png", Some("What color?"));
    assert!(
        bodies.len() >= 3,
        "outer + media request + outer: {}",
        bodies.len()
    );
    let body = serde_json::from_str::<serde_json::Value>(&bodies[1]).expect("media request json");
    assert_eq!(body["model"], "vision", "{}", bodies[1]);
    assert!(bodies[1].contains("What color?"), "query forwarded");
    let system = system_text(&bodies[1]);
    assert!(system.is_empty(), "media request carries no system prompt");
    drop(bodies);

    // A text-only session model (no media_read override) is an err string.
    tree.write(
        "cfg/config.json",
        &json!({
            "model": "textonly",
            "providers": {
                "magpie": {"api": "openai-compatible", "base_url": "http://placeholder", "api_key": "k"}
            },
            "models": {
                "textonly": {"provider": "magpie"}
            }
        })
        .to_string(),
    );
    let (bodies, _) = media_read_run(&tree, "pic.png", None);
    assert_eq!(bodies.len(), 2, "no media request for a text-only model");
    assert!(
        !bodies[1].contains("data:image/"),
        "no media request for a text-only model"
    );
    assert!(
        bodies[1].contains("model textonly does not accept image input"),
        "err string in tool result: {}",
        &bodies[1][..bodies[1].len().min(400)]
    );
}
