use super::{
    AgentHook, DEFAULT_MEMORY_LIMIT_BYTES, Limits, ToolHook, execute, no_tool_calls, tool_hook,
    unavailable_agent,
};
use crate::tools::ToolOutput;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
pub(super) fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oir-codemode-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
pub(super) fn tool_ctx(dir: &Path) -> crate::tools::ToolCtx {
    crate::tools::ToolCtx {
        cwd: dir.to_owned(),
        ..crate::tools::ToolCtx::default()
    }
}
pub(super) async fn run(script: &str, tools: &str, hook: ToolHook, agent: AgentHook) -> ToolOutput {
    super::run_script(script, tools, hook, agent).await
}
pub(super) fn limits(memory_limit_bytes: usize, timeout_ms: Option<u64>) -> Limits {
    Limits {
        memory_limit_bytes,
        timeout_ms,
    }
}
pub(super) async fn exec(script: &str, limits: &Limits) -> ToolOutput {
    exec_with(
        script,
        limits,
        &CancellationToken::new(),
        unavailable_agent(),
    )
    .await
}
pub(super) async fn exec_with(
    script: &str,
    limits: &Limits,
    cancel: &CancellationToken,
    agent: AgentHook,
) -> ToolOutput {
    execute(
        script,
        "default",
        "[]",
        limits,
        cancel,
        no_tool_calls(),
        agent,
    )
    .await
}
pub(super) async fn exec_timeout(script: &str, timeout_ms: u64) -> ToolOutput {
    exec(
        script,
        &limits(DEFAULT_MEMORY_LIMIT_BYTES, Some(timeout_ms)),
    )
    .await
}
pub(super) async fn exec_agent(script: &str, timeout_ms: u64, agent: AgentHook) -> ToolOutput {
    exec_with(
        script,
        &limits(DEFAULT_MEMORY_LIMIT_BYTES, Some(timeout_ms)),
        &CancellationToken::new(),
        agent,
    )
    .await
}
#[tokio::test]
async fn codemode_script_cases() {
    let default_limits = Limits::default();
    assert_eq!(DEFAULT_MEMORY_LIMIT_BYTES, 64 * 1024 * 1024);
    let __a = &default_limits.memory_limit_bytes;
    let __b = &DEFAULT_MEMORY_LIMIT_BYTES;
    assert_eq!(__a, __b);
    assert_eq!(default_limits.timeout_ms, None);
    for script in ["", "   ", "\n\t"] {
        let out = run(script, "[]", no_tool_calls(), unavailable_agent()).await;
        assert!(out.is_error, "{script:?} must be an error");
        let __a = out.content.contains("code is required");
        assert!(__a, "{script:?}: {}", out.content);
    }
    // tools.read on an image is an error (OIR-108): the script sees the
    // message through the thrown bridge error, not a {text, images} value.
    let dir = tmp_dir("image");
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        2,
        1,
        image::Rgb([200, 30, 30]),
    ));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");
    std::fs::write(dir.join("pic.png"), &png).expect("seed png");
    let __a0 = "return await tools.read({ path: \"pic.png\" });";
    let out = run(__a0, "[]", tool_hook(tool_ctx(&dir)), unavailable_agent()).await;
    let _ = std::fs::remove_dir_all(&dir);
    let __a = !out.is_error;
    assert!(__a, "tool failure is a string result: {}", out.content);
    let __a = out
        .content
        .contains("error: pic.png is an image file; use media_read");
    assert!(__a, "{}", out.content);
    assert!(
        !out.content.contains("iVBOR"),
        "base64 must stay out of the text content: {}",
        out.content
    );
    assert!(out.images.is_empty(), "{}", out.content);
    let dir = tmp_dir("tools");
    std::fs::write(dir.join("seed.txt"), "hello from seed\n").expect("seed file");
    let script = "log({ tools: ALL_TOOLS.map(t => t.name).sort().join(\",\") }); return await tools.read({ path: \"seed.txt\" });";
    let tools = r#"[{"name":"read","description":"Read a file"},{"name":"write","description":"Write a file"}]"#;
    let hook = tool_hook(tool_ctx(&dir));
    let out = run(script, tools, hook, unavailable_agent()).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.images.is_empty(), "text read carries no images");
    assert!(out.content.contains("hello from seed"), "{}", out.content);
    assert!(!out.content.contains("KiB"), "footer: {}", out.content);
    let __a = out.content.contains("<tools>read,write</tools>");
    assert!(__a, "{}", out.content);
    let __a = out.content.trim_end().ends_with("</log>");
    assert!(__a, "{}", out.content);
    let dir = tmp_dir("bg");
    let mut tool_ctx = tool_ctx(&dir);
    tool_ctx.session = Some("codemode-bg-session".to_owned());
    let script = concat!(
        "const h = await tools.bash({command: \"printf bg-ok; sleep 0.3\", background: true}); ",
        "const m = String(h).match(/\\[job (j\\d+) pid/); const id = m ? m[1] : \"unknown\"; ",
        "await tools.bash({command: \"sleep 0.6\"}); ",
        "const s = await tools.process({action: \"status\", job_id: id}); ",
        "const l = await tools.process({action: \"list\"}); ",
        "return h + \"\\n\" + s + \"\\n\" + l;"
    );
    let out = run(script, "[]", tool_hook(tool_ctx), unavailable_agent()).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("[job j"), "{}", out.content);
    assert!(out.content.contains("bg-ok"), "{}", out.content);
    assert!(out.content.contains("completed"), "{}", out.content);
    // process list rendered the job with its tab-separated status column.
    assert!(
        out.content.contains("\tcompleted") || out.content.contains("\trunning"),
        "process list line missing in {}",
        out.content
    );
    let __a0 = "const keep=[]; for(;;) keep.push(\"x\".repeat(256 * 1024));";
    let out = exec(__a0, &limits(8 * 1024 * 1024, Some(5_000))).await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("out of memory"), "{}", out.content);
    let started = Instant::now();
    let out = exec_timeout("while (true) {}", 50).await;
    let elapsed = started.elapsed();
    assert!(out.is_error, "{}", out.content);
    let __a = out.content.contains("timed out after 50 ms");
    assert!(__a, "{}", out.content);
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
    let cancel = CancellationToken::new();
    let thread_cancel = cancel.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        thread_cancel.cancel();
    });
    let started = Instant::now();
    let __a0 = "while (true) {}";
    let __a1 = &limits(DEFAULT_MEMORY_LIMIT_BYTES, Some(5_000));
    let out = exec_with(__a0, __a1, &cancel, unavailable_agent()).await;
    let elapsed = started.elapsed();
    let _ = thread.join();
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("cancelled"), "{}", out.content);
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
}
