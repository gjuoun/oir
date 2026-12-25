use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use super::{DEFAULT_MEMORY_LIMIT_BYTES, DEFAULT_TIMEOUT_MS, Limits, execute, unavailable_agent};
use crate::tools::ToolOutput;

fn no_tool_calls() -> impl FnMut(&str, &serde_json::Value) -> ToolOutput {
    |name: &str, _input: &serde_json::Value| -> ToolOutput {
        panic!("no inner tool call expected, got {name}")
    }
}

#[tokio::test]
async fn codemode_default_limits() {
    assert_eq!(DEFAULT_MEMORY_LIMIT_BYTES, 64 * 1024 * 1024);
    assert_eq!(DEFAULT_TIMEOUT_MS, 60_000);
    let limits = Limits::default();
    assert_eq!(limits.memory_limit_bytes, DEFAULT_MEMORY_LIMIT_BYTES);
    assert_eq!(limits.timeout_ms, DEFAULT_TIMEOUT_MS);

    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let mut no_calls = no_tool_calls();
    for script in ["", "   ", "\n\t"] {
        let out = execute(script, &limits, &cancel, &mut no_calls, unavailable_agent()).await;
        assert!(out.is_error, "{script:?} must be an error");
        assert!(
            out.content.contains("code is required"),
            "{script:?}: {}",
            out.content
        );
    }
}

#[tokio::test]
async fn codemode_script_text_console_return() {
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let mut no_calls = no_tool_calls();
    let out = execute(
        "console.log(\"line1\", {a:1}); console.warn(\"line2\"); text(\"note\"); return \"value\";",
        &limits,
        &cancel,
        &mut no_calls,
        unavailable_agent(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    for needle in [
        "line1 {\"a\":1}",
        "line2",
        "note",
        "value",
        "[codemode: 0 tool calls",
    ] {
        assert!(
            out.content.contains(needle),
            "missing {needle:?} in {}",
            out.content
        );
    }

    let mut boom_calls = no_tool_calls();
    let boom = execute(
        "throw new Error(\"boom\")",
        &limits,
        &cancel,
        &mut boom_calls,
        unavailable_agent(),
    )
    .await;
    assert!(boom.is_error, "{}", boom.content);
    assert!(boom.content.contains("boom"), "{}", boom.content);
}

#[cfg(feature = "image")]
#[tokio::test]
async fn codemode_tools_read_image_is_text_only() {
    // Q2 default: tools.read on an image returns the text line to the
    // script and does not throw; the base64 data never reaches JS.
    let dir: PathBuf =
        std::env::temp_dir().join(format!("oir-codemode-image-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        2,
        1,
        image::Rgb([200, 30, 30]),
    ));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");
    std::fs::write(dir.join("pic.png"), &png).expect("seed png");
    let tool_ctx = crate::tools::ToolCtx {
        cwd: dir.clone(),
        ..crate::tools::ToolCtx::default()
    };
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "return await tools.read({ path: \"pic.png\" });",
        &limits,
        &cancel,
        &mut |name: &str, input: &serde_json::Value| crate::tools::execute(name, input, &tool_ctx),
        unavailable_agent(),
    )
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "image read must not throw: {}", out.content);
    assert!(
        out.content.contains(&format!(
            "[image/png image pic.png, {} bytes, 2x1]",
            png.len()
        )),
        "{}",
        out.content
    );
    assert!(
        !out.content.contains("iVBOR"),
        "base64 data must not reach the script: {}",
        out.content
    );
}

#[tokio::test]
async fn codemode_tools_read_return() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("oir-codemode-tools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    std::fs::write(dir.join("seed.txt"), "hello from seed\n").expect("seed file");
    let tool_ctx = crate::tools::ToolCtx {
        cwd: dir.clone(),
        ..crate::tools::ToolCtx::default()
    };
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let out = execute(
        "console.log(ALL_TOOLS.map(t => t.name).sort().join(\",\")); return await tools.read({ path: \"seed.txt\" });",
        &limits,
        &cancel,
        &mut |name: &str, input: &serde_json::Value| crate::tools::execute(name, input, &tool_ctx),
        unavailable_agent(),
    )
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("hello from seed"), "{}", out.content);
    assert!(
        out.content.contains("[codemode: 1 tool call"),
        "{}",
        out.content
    );
    let first_line = out.content.lines().next().unwrap_or_default();
    assert!(
        first_line.contains("read") && first_line.contains("write"),
        "ALL_TOOLS line: {first_line}"
    );
}

#[tokio::test]
async fn codemode_bash_background_and_process() {
    let dir: PathBuf = std::env::temp_dir().join(format!("oir-codemode-bg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let tool_ctx = crate::tools::ToolCtx {
        cwd: dir.clone(),
        session: Some("codemode-bg-session".to_owned()),
        ..crate::tools::ToolCtx::default()
    };
    let limits = Limits::default();
    let cancel = CancellationToken::new();
    let script = concat!(
        "const h = await tools.bash({command: \"printf bg-ok; sleep 0.3\", background: true}); ",
        "const m = String(h).match(/\\[job (j\\d+) pid/); const id = m ? m[1] : \"unknown\"; ",
        "let s = \"\"; for (let i = 0; i < 100; i++) { ",
        "s = await tools.process({action: \"status\", job_id: id}); ",
        "if (String(s).includes(\"completed\")) break; ",
        "await tools.bash({command: \"sleep 0.05\"}); } ",
        "const l = await tools.process({action: \"list\"}); ",
        "return h + \"\\n\" + s + \"\\n\" + l;"
    );
    let out = execute(
        script,
        &limits,
        &cancel,
        &mut |name: &str, input: &serde_json::Value| crate::tools::execute(name, input, &tool_ctx),
        unavailable_agent(),
    )
    .await;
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
}

#[tokio::test]
async fn codemode_limits_memory() {
    let limits = Limits {
        memory_limit_bytes: 8 * 1024 * 1024,
        timeout_ms: 5_000,
    };
    let cancel = CancellationToken::new();
    let mut no_calls = no_tool_calls();
    let out = execute(
        "const keep=[]; for(;;) keep.push(\"x\".repeat(256 * 1024));",
        &limits,
        &cancel,
        &mut no_calls,
        unavailable_agent(),
    )
    .await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("out of memory"), "{}", out.content);
}

#[tokio::test]
async fn codemode_limits_timeout() {
    let limits = Limits {
        memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        timeout_ms: 50,
    };
    let cancel = CancellationToken::new();
    let mut no_calls = no_tool_calls();
    let started = Instant::now();
    let out = execute(
        "while (true) {}",
        &limits,
        &cancel,
        &mut no_calls,
        unavailable_agent(),
    )
    .await;
    let elapsed = started.elapsed();
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("timed out after 50 ms"),
        "{}",
        out.content
    );
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
}

#[tokio::test]
async fn codemode_limits_cancel() {
    let limits = Limits {
        memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        timeout_ms: 5_000,
    };
    let cancel = CancellationToken::new();
    let thread_cancel = cancel.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        thread_cancel.cancel();
    });
    let mut no_calls = no_tool_calls();
    let started = Instant::now();
    let out = execute(
        "while (true) {}",
        &limits,
        &cancel,
        &mut no_calls,
        unavailable_agent(),
    )
    .await;
    let elapsed = started.elapsed();
    let _ = thread.join();
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("cancelled"), "{}", out.content);
    assert!(elapsed < Duration::from_secs(2), "elapsed {elapsed:?}");
}
