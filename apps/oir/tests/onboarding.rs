//! Real-binary e2e for first-run guidance (W-23): a non-TTY turn
//! prints guidance and writes nothing; `oir init` writes the
//! placeholder template non-interactively, and is a no-op when a
//! provider+model already exist.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]
use std::path::Path;
#[path = "e2e_support/mod.rs"]
mod support;
use support::{run_oir, temp_root};
fn assert_guidance(out: &std::process::Output, cfg: &Path) {
    let __a = out.status.code();
    let __b = Some(2);
    assert_eq!(__a, __b, "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let path = cfg.join("config.json").display().to_string();
    for needle in [
        path.as_str(),
        "${OPENAI_API_KEY}",
        "OIR_CONFIG_DIR",
        "oir init",
        "https://oir.qqntt.com/docs/configuration/",
    ] {
        let __a = stderr.contains(needle);
        assert!(__a, "guidance missing {needle:?}: {stderr}");
    }
    let __a = !stderr.contains("oir setup");
    assert!(__a, "guidance omits setup: {stderr}");
    assert!(!cfg.join("config.json").exists(), "no config written");
}
#[tokio::test]
async fn non_tty_turn_prints_guidance_and_writes_nothing() {
    let root = temp_root("onboarding-turn");
    let out = run_oir(&root, &["-p", "hi"]).await;
    assert_guidance(&out, &root.join("cfg"));
    let _ = std::fs::remove_dir_all(&root);
    // init writes the template:
    let root = temp_root("onboarding-init");
    let cfg = root.join("cfg");
    let out = run_oir(&root, &["init"]).await;
    let __a = out.status.success();
    assert!(__a, "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let path = cfg.join("config.json").display().to_string();
    assert!(stdout.contains(&path), "prints config path: {stdout}");
    let __a = stdout.contains("https://oir.qqntt.com/docs/configuration/");
    assert!(__a, "prints docs url: {stdout}");
    let body = std::fs::read_to_string(cfg.join("config.json")).unwrap();
    for needle in ["YOUR_API_KEY", "gpt-5"] {
        assert!(body.contains(needle), "missing {needle:?}: {body}");
    }
    let _ = std::fs::remove_dir_all(&root);
    // init with an existing config is a no-op:
    let root = temp_root("onboarding-existing");
    let cfg = root.join("cfg");
    let body = r#"{"model":"m1","providers":{"p":{"api":"openai-compatible","base_url":"http://127.0.0.1:9/v1","api_key":"k"}},"models":{"m1":{"provider":"p"}}}"#;
    std::fs::write(cfg.join("config.json"), body).unwrap();
    let before = std::fs::read(cfg.join("config.json")).unwrap();
    let out = run_oir(&root, &["init"]).await;
    let __a = out.status.success();
    assert!(__a, "init stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let __a = stdout.contains("already configured");
    assert!(__a, "init stdout: {stdout}");
    assert_eq!(std::fs::read(cfg.join("config.json")).unwrap(), before);
    let _ = std::fs::remove_dir_all(&root);
}
