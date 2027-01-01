//! Shared harness for the tools tests: execution/assert helpers.
use super::super::{ToolCtx, ToolOutput, execute};
use image::{DynamicImage, ImageFormat, RgbImage};
use serde_json::{Value, json};
/// (helpers moved out of mod.rs for the 300-line gate)
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};
/// Execute a tool and return its raw output.
pub(crate) async fn exec(ctx: &ToolCtx, name: &str, args: Value) -> ToolOutput {
    execute(name, &args, ctx).await
}
/// Execute a tool that must succeed.
pub(crate) async fn exec_ok(ctx: &ToolCtx, name: &str, args: Value) -> ToolOutput {
    let out = exec(ctx, name, args).await;
    assert!(!out.is_error, "{}", out.content);
    out
}
/// Execute a tool that must fail.
pub(crate) async fn exec_err(ctx: &ToolCtx, name: &str, args: Value) -> ToolOutput {
    let out = exec(ctx, name, args).await;
    assert!(out.is_error, "{}", out.content);
    out
}
/// Assert every needle appears in `content` (case name in the message).
pub(crate) fn assert_contains_all(content: &str, needles: &[&str]) {
    for needle in needles {
        assert!(content.contains(needle), "missing {needle:?} in {content}");
    }
}
/// Extract the job id from a `[job <id> ...]` handle.
pub(crate) fn job_id_of(content: &str) -> String {
    let start = content.find("[job ").expect("job handle") + 5;
    let rest = &content[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}
/// Poll `process status` until its content contains `needle`.
pub(crate) async fn poll_status(ctx: &ToolCtx, id: &str, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = exec(ctx, "process", json!({"action": "status", "job_id": id})).await;
        if out.content.contains(needle) {
            return out.content;
        }
        let __a = Instant::now() < deadline;
        assert!(__a, "timed out waiting for {needle:?} in {}", out.content);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
/// Kill a job and assert the exact `[job <id> killed]` reply.
pub(crate) async fn kill_ok(ctx: &ToolCtx, id: &str) {
    let killed = exec_ok(ctx, "process", json!({"action": "kill", "job_id": id})).await;
    assert_eq!(killed.content, format!("[job {id} killed]"));
}
/// A solid-color image encoded for real in `format`.
pub(crate) fn encoded(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        w,
        h,
        image::Rgba([200, 30, 30, 255]),
    ));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, format).unwrap();
    buf.into_inner()
}
pub(crate) fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    encoded(w, h, ImageFormat::Png)
}
/// Deterministic LCG noise: incompressible, so encodings stay huge.
pub(crate) fn noise_encoded(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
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
pub(crate) fn noise_png(w: u32, h: u32) -> Vec<u8> {
    noise_encoded(w, h, ImageFormat::Png)
}
#[path = "../../../e2e_support/b64.rs"]
mod b64;
pub(crate) use b64::decoded_dims;
const SPILL_MARKER: &str = "The full output is saved at ";
/// Extract the spilled file path from a spill note.
pub(crate) fn spilled_path(content: &str) -> PathBuf {
    let rest = &content[content.find(SPILL_MARKER).expect("spill note") + SPILL_MARKER.len()..];
    PathBuf::from(&rest[..rest.find(';').expect("path terminator")])
}
