//! Real-binary e2e for OIR-108 media_read: the mock completions server
//! answers request 1 with a codemode tool_call running tools.media_read;
//! request 2 is media_read's own model request and must carry the image
//! plus the query; request 3 carries the answer as the codemode tool result.
use super::mock::{
    MockServer, TempTree, b64_decode, completions_text, completions_tool_call, decoded_dims,
    extract_image, noise_png, run_oir, solid_image, system_text,
};
use image::ImageFormat;
use serde_json::json;
fn solid_png(w: u32, h: u32) -> Vec<u8> {
    solid_image(w, h, ImageFormat::Png)
}
fn solid_bmp(w: u32, h: u32) -> Vec<u8> {
    solid_image(w, h, ImageFormat::Bmp)
}
const MAX_B64: usize = 4 * 1024 * 1024 + 512 * 1024;
const ANSWER: &str = "a red image";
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
    let __a0 = &["-p", "hi", "--output-format", "json"];
    let out = run_oir(tree, &tree.work(), &server, __a0);
    assert!(out.success, "stdout: {} stderr: {}", out.stdout, out.stderr);
    let requests = server.requests();
    let bodies: Vec<String> = requests.iter().map(|r| r.body.clone()).collect();
    (bodies, out.stdout)
}
fn assert_three_bodies(bodies: &[String]) {
    let __a = bodies.len() >= 3;
    assert!(__a, "outer + media request + outer: {}", bodies.len());
}
#[test]
fn config_bind_media_read_e2e_big_png_resized() {
    let tree = TempTree::new("media-read-big");
    std::fs::write(tree.work().join("big.png"), noise_png(3000, 3000)).unwrap();
    let (bodies, _) = media_read_run(&tree, "big.png", Some("What is in this image?"));
    assert_three_bodies(&bodies);
    let (media, b64) = extract_image(&bodies[1]);
    let __h1 = media == "image/png" || media == "image/jpeg";
    assert!(__h1, "resized candidate media {media}");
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
#[allow(clippy::type_complexity)]
fn config_bind_media_read_e2e_bmp_tiny_and_answer() {
    // (tag, file, bytes, query, check)
    let tiny = solid_png(4, 3);
    let __t0 = "media-read-answer";
    let cases: &[(&str, &str, Vec<u8>, Option<&str>, &str)] = &[
        ("media-read-bmp", "x.bmp", solid_bmp(3, 2), None, "bmp"),
        ("media-read-tiny", "tiny.png", tiny.clone(), None, "tiny"),
        (__t0, "pic.png", solid_png(2, 1), None, "answer"),
    ];
    for (tag, file, bytes, query, check) in cases {
        let tree = TempTree::new(tag);
        std::fs::write(tree.work().join(file), bytes).unwrap();
        let (bodies, _) = media_read_run(&tree, file, *query);
        assert_three_bodies(&bodies);
        match *check {
            "bmp" => {
                let (media, b64) = extract_image(&bodies[1]);
                assert_eq!(media, "image/png", "{check}");
                assert_eq!(decoded_dims(&b64), (3, 2), "{check}");
                let __a = bodies[1].contains("Describe this image.");
                assert!(__a, "{check}: default query in media request");
            }
            "tiny" => {
                let (media, b64) = extract_image(&bodies[1]);
                assert_eq!(media, "image/png", "{check}");
                assert_eq!(b64_decode(&b64), tiny, "{check}");
            }
            _ => {
                assert!(
                    bodies[2].contains(ANSWER),
                    "{check}: parent request carries the media_read answer as the tool result"
                );
                assert!(
                    !bodies[2].contains("data:image/"),
                    "{check}: no image data reaches the parent request: {}",
                    &bodies[2][..bodies[2].len().min(400)]
                );
            }
        }
    }
}
#[test]
fn config_bind_media_read_e2e_configured_model_and_text_only_error() {
    let tree = TempTree::new("media-read-config");
    std::fs::write(tree.work().join("pic.png"), solid_png(2, 1)).unwrap();
    tree.write("cfg/config.json", r#"{"model":"group/flash","media_read":{"image":"vision"},"providers":{"acme":{"api":"openai-compatible","base_url":"http://placeholder","api_key":"k"}},"models":{"group/flash":{"provider":"acme","input":["text","image"]},"vision":{"provider":"acme","input":["text","image"]},"textonly":{"provider":"acme"}}}"#);
    let (bodies, _) = media_read_run(&tree, "pic.png", Some("What color?"));
    assert_three_bodies(&bodies);
    let body = serde_json::from_str::<serde_json::Value>(&bodies[1]).expect("media request json");
    assert_eq!(body["model"], "vision", "{}", bodies[1]);
    assert!(bodies[1].contains("What color?"), "query forwarded");
    let system = system_text(&bodies[1]);
    assert!(system.is_empty(), "media request carries no system prompt");
    drop(bodies);
    // A text-only session model (no media_read override) is an err string.
    tree.write("cfg/config.json", r#"{"model":"textonly","providers":{"acme":{"api":"openai-compatible","base_url":"http://placeholder","api_key":"k"}},"models":{"textonly":{"provider":"acme"}}}"#);
    let (bodies, _) = media_read_run(&tree, "pic.png", None);
    assert_eq!(bodies.len(), 2, "no media request for a text-only model");
    let __a = !bodies[1].contains("data:image/");
    assert!(__a, "no media request for a text-only model");
    assert!(
        bodies[1].contains("model textonly does not accept image input"),
        "err string in tool result: {}",
        &bodies[1][..bodies[1].len().min(400)]
    );
}
