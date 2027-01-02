use super::{
    AgentHook, DEFAULT_MEMORY_LIMIT_BYTES, Limits, ToolFuture, ToolHook, execute, no_tool_calls,
    tool_hook, unavailable_agent,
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
pub(super) fn tool_def(
    name: impl Into<String>,
    description: impl Into<String>,
    schema: serde_json::Value,
) -> crate::kernel::llm::ToolDef {
    crate::kernel::llm::ToolDef::new(name, description, schema)
}
pub(super) async fn run(
    script: &str,
    defs: &[crate::kernel::llm::ToolDef],
    hook: ToolHook,
    agent: AgentHook,
) -> ToolOutput {
    super::run_script(script, defs, hook, agent).await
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
        &[],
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
        let out = run(script, &[], no_tool_calls(), unavailable_agent()).await;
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
    let out = run(__a0, &[], tool_hook(tool_ctx(&dir)), unavailable_agent()).await;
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
    let script = "log({ tools: (api.get(\"read\").length > 0 && api.get(\"write\").length > 0) ? \"found\" : \"missing\" }); return await tools.read({ path: \"seed.txt\" });";
    let tools = vec![
        tool_def("read", "Read a file", serde_json::json!({"type": "object"})),
        tool_def(
            "write",
            "Write a file",
            serde_json::json!({"type": "object"}),
        ),
    ];
    let hook = tool_hook(tool_ctx(&dir));
    let out = run(script, &tools, hook, unavailable_agent()).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.images.is_empty(), "text read carries no images");
    assert!(out.content.contains("hello from seed"), "{}", out.content);
    assert!(!out.content.contains("KiB"), "footer: {}", out.content);
    let __a = out.content.contains("<tools>found</tools>");
    assert!(__a, "{}", out.content);
    let __a = out.content.trim_end().ends_with("</log>");
    assert!(__a, "{}", out.content);
    let dir = tmp_dir("bg");
    let mut tool_ctx = tool_ctx(&dir);
    tool_ctx.session = Some("codemode-bg-session".to_owned());
    let script = concat!(
        "const h = await tools.bash({command: \"printf bg-ok; sleep 0.3\", background: true, notify: false}); ",
        "const m = String(h).match(/\\[job (j\\d+) pid/); const id = m ? m[1] : \"unknown\"; ",
        "await tools.bash({command: \"sleep 0.6\"}); ",
        "const s = await tools.job_status({job_id: id}); ",
        "const l = await tools.job_list({}); ",
        "return h + \"\\n\" + s + \"\\n\" + l;"
    );
    let sid = tool_ctx.session.clone().unwrap_or_default();
    let real_hook = tool_hook(tool_ctx);
    let hook: ToolHook =
        std::rc::Rc::new(move |name: &str, input: &serde_json::Value| -> ToolFuture {
            let name = name.to_owned();
            let input = input.clone();
            let real_hook = std::rc::Rc::clone(&real_hook);
            let sid = sid.clone();
            Box::pin(async move {
                if name != "job_list" && name != "job_status" {
                    return (real_hook)(&name, &input).await;
                }
                let res = if name == "job_list" {
                    crate::kernel::turn::job_list(&sid)
                } else {
                    let job_id = input
                        .get("job_id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    let tail = input
                        .get("tail_lines")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| usize::try_from(n).ok())
                        .unwrap_or(50);
                    match crate::kernel::store::Store::open(":memory:") {
                        Ok(store) => crate::kernel::turn::job_status(&store, &sid, job_id, tail),
                        Err(err) => Err(format!("store open failed: {err}")),
                    }
                };
                match res {
                    Ok(content) => ToolOutput::ok(content),
                    Err(err) => ToolOutput::err(err),
                }
            })
        });
    let out = run(script, &[], hook, unavailable_agent()).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("[job j"), "{}", out.content);
    assert!(out.content.contains("bg-ok"), "{}", out.content);
    assert!(out.content.contains("bash done"), "{}", out.content);
    assert!(out.content.contains("exit_code 0"), "{}", out.content);
    assert!(!out.content.contains("error: "), "{}", out.content);
    // job_list rendered the owned job row with its tab-separated kind/state columns.
    assert!(
        out.content.contains("\tbash\tdone\t"),
        "job_list line missing in {}",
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
