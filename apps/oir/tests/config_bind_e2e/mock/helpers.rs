use super::server::{Captured, MockServer};
use super::{
    RunOutcome, TempTree, anthropic_text, assert_ok, completions_text, completions_tool_call,
    gemini_text, last_json_line, message_texts, responses_text, run_oir_with,
};
use image::{DynamicImage, ImageFormat, RgbImage};
use serde_json::json;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
/// Four-wire mock answering "ok" on every endpoint.
pub fn ok_mock() -> MockServer {
    MockServer::start(|_, path, _| {
        if path.ends_with("/responses") {
            responses_text("ok")
        } else if path.ends_with("/messages") {
            anthropic_text("ok")
        } else if path.contains("streamGenerateContent") {
            gemini_text("ok")
        } else {
            completions_text("ok")
        }
    })
}
/// `run_oir_with` in the tree's work dir (the common call shape).
pub fn run_env(
    tree: &TempTree,
    server: &MockServer,
    args: &[&str],
    set_env: &[(&str, &str)],
    remove_env: &[&str],
) -> RunOutcome {
    run_oir_with(tree, &tree.work(), server, args, set_env, remove_env)
}
/// `run_oir` in the tree's work dir.
pub fn run_here(tree: &TempTree, server: &MockServer, args: &[&str]) -> RunOutcome {
    run_oir_with(tree, &tree.work(), server, args, &[], &[])
}
/// Mock for delegate-to-worker tests.
pub fn delegate_mock(
    child_text: &str,
    call_id: &str,
    args: serde_json::Value,
    final_text: &str,
) -> MockServer {
    let parent_n = std::sync::Arc::new(AtomicUsize::new(0));
    let child_text = child_text.to_owned();
    let call_id = call_id.to_owned();
    let final_text = final_text.to_owned();
    MockServer::start(move |_, _, body| {
        if body.contains("<active_agent") {
            completions_text(&child_text)
        } else if parent_n.fetch_add(1, Ordering::SeqCst) == 0 {
            completions_tool_call(&call_id, "agent_prompt", &args)
        } else {
            completions_text(&final_text)
        }
    })
}
/// Run a delegate mock in `tree` and return (outcome, captured requests).
pub fn delegate_run(
    tree: &TempTree,
    child_text: &str,
    call_id: &str,
    args: serde_json::Value,
    final_text: &str,
    input: &str,
) -> (RunOutcome, Vec<Captured>) {
    let server = delegate_mock(child_text, call_id, args, final_text);
    let out = run_here(tree, &server, &["-p", input, "--output-format", "json"]);
    assert_ok(&out);
    let reqs = server.requests();
    assert!(reqs.len() >= 3, "parent+child+parent requests");
    (out, reqs)
}
/// The standard worker preset definition used by delegate tests.
pub fn write_worker(tree: &TempTree) {
    tree.write(
        "work/.oir/agents/worker.md",
        "---\ndescription: test worker\n---\nYou are a worker agent. Complete the task and report concisely.\n",
    );
}
/// Assert a non-empty prompt_cache_key was sent.
pub fn assert_cache_key(body: &serde_json::Value) {
    assert!(
        body["prompt_cache_key"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "{body}"
    );
}
/// Assert a run ended with a non-error result line.
pub fn assert_ok_result(out: &RunOutcome) {
    let result = last_json_line(&out.stdout);
    assert_eq!(result["is_error"], json!(false), "{result}");
    assert_ne!(result["stop_reason"], json!("error"), "{result}");
}
/// Assert every needle appears in `content`.
pub fn assert_contains_all(content: &str, needles: &[&str]) {
    for needle in needles {
        assert!(content.contains(needle), "missing {needle:?} in {content}");
    }
}
/// Extract the job id from a `[job <id> ...]` handle.
pub fn job_id_of(content: &str) -> String {
    let start = content.find("[job ").expect("job handle") + 5;
    let rest = &content[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}
/// Find the nth (0-based from the end if `from_end`) tool_result line.
pub fn tool_result_line(
    lines: &[serde_json::Value],
    name: &str,
    from_end: bool,
) -> serde_json::Value {
    let found = if from_end {
        lines
            .iter()
            .rev()
            .find(|l| l["type"] == "tool_result" && l["name"] == name)
    } else {
        lines
            .iter()
            .find(|l| l["type"] == "tool_result" && l["name"] == name)
    };
    found.cloned().expect("tool_result event")
}
/// Is this captured request from the child (subagent) session?
pub fn is_child(req: &Captured) -> bool {
    req.body.contains("<active_agent")
}
/// Parent requests (no active_agent marker), in order.
pub fn parent_requests(reqs: &[Captured]) -> Vec<&Captured> {
    reqs.iter().filter(|r| !is_child(r)).collect()
}
/// The (first) child request.
pub fn child_request(reqs: &[Captured]) -> &Captured {
    reqs.iter().find(|r| is_child(r)).expect("child request")
}
/// Message texts of parent requests after the first (skips the ack turn).
pub fn later_parent_texts(reqs: &[Captured]) -> Vec<String> {
    parent_requests(reqs)
        .into_iter()
        .skip(1)
        .map(|r| message_texts(&r.body))
        .collect()
}
/// Assert any of `texts` contains `needle`.
pub fn assert_any_contains(texts: &[String], needle: &str) {
    let __a = texts.iter().any(|t| t.contains(needle));
    assert!(__a, "missing {needle:?} in {texts:?}");
}
/// Assert exactly the three anthropic cache_control markers equal `marker`.
pub fn assert_three_markers(body: &serde_json::Value, marker: &serde_json::Value) {
    assert_eq!(body["system"][0]["cache_control"], *marker, "{body}");
    let tools = body["tools"].as_array().expect("tools sent");
    let __a = &tools.last().expect("last tool")["cache_control"];
    let __b = marker;
    assert_eq!(__a, __b, "{body}");
    let messages = body["messages"].as_array().expect("messages");
    let __c1 = messages.last().expect("last message")["content"].as_array();
    let last_blocks = __c1.expect("last message blocks");
    let __a = &last_blocks.last().expect("last block")["cache_control"];
    let __b = marker;
    assert_eq!(__a, __b, "{body}");
    let __a = body.to_string().matches("cache_control").count();
    assert_eq!(__a, 3, "exactly system+tool+message markers: {body}");
    assert!(body.get("cache_control").is_none(), "no top-level: {body}");
}
fn encode(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}
/// Deterministic LCG noise PNG (incompressible).
pub fn noise_png(w: u32, h: u32) -> Vec<u8> {
    let mut buf = RgbImage::new(w, h);
    let mut s: u32 = 0x1234_5678;
    for p in buf.pixels_mut() {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let b = s.to_be_bytes();
        *p = image::Rgb([b[1], b[2], b[3]]);
    }
    encode(&DynamicImage::ImageRgb8(buf), ImageFormat::Png)
}
/// Solid-color image in `format`.
pub fn solid_image(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
    encode(
        &DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]))),
        format,
    )
}
#[path = "../../e2e_support/b64.rs"]
mod b64;
pub use b64::{b64_decode, decoded_dims};
/// Extract (media_type, base64) from the data URL in a completions body.
pub fn extract_image(body: &str) -> (String, String) {
    let start = body.find("data:image/").expect("image data URL in body");
    let rest = &body[start..];
    let media_end = rest.find(";base64,").expect("base64 marker");
    let media = rest["data:".len()..media_end].to_string();
    let b64_start = media_end + ";base64,".len();
    let b64_end = rest[b64_start..].find('"').expect("closing quote") + b64_start;
    (media, rest[b64_start..b64_end].to_string())
}
