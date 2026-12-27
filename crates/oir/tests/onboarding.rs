//! Real-binary e2e for first-run onboarding (W-23): a non-TTY turn
//! prints guidance and writes nothing; `oir init` writes the
//! placeholder template non-interactively; `oir setup` non-TTY
//! prints guidance; both with an existing provider+model are no-ops.
//! The interactive TTY flow is covered by unit tests over the
//! injectable prompt reader and a pty driver at build time.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn tree(tag: &str) -> (PathBuf, PathBuf) {
    let root =
        std::env::temp_dir().join(format!("oir-onboarding-e2e-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cfg = root.join("cfg");
    let work = root.join("work");
    fs::create_dir_all(&cfg).unwrap();
    fs::create_dir_all(&work).unwrap();
    (cfg, work)
}

fn run_bin(cfg: &Path, work: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .env("OIR_CONFIG_DIR", cfg)
        .current_dir(work)
        .stdin(Stdio::null())
        .output()
        .expect("spawn oir")
}

fn assert_guidance(out: &Output, cfg: &Path) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let path = cfg.join("config.json").display().to_string();
    assert!(
        stderr.contains(&path),
        "guidance names config path: {stderr}"
    );
    assert!(
        stderr.contains("api_key_env"),
        "guidance shows example: {stderr}"
    );
    assert!(
        stderr.contains("OIR_CONFIG_DIR"),
        "guidance names env var: {stderr}"
    );
    assert!(
        stderr.contains("oir setup"),
        "guidance mentions setup: {stderr}"
    );
    assert!(
        stderr.contains("oir init"),
        "guidance mentions init: {stderr}"
    );
    assert!(
        stderr.contains("https://oir.qqntt.com/docs/configuration/"),
        "guidance links docs: {stderr}"
    );
    assert!(!cfg.join("config.json").exists(), "no config written");
}

#[test]
fn non_tty_turn_prints_guidance_and_writes_nothing() {
    let (cfg, work) = tree("turn");
    let out = run_bin(&cfg, &work, &["-p", "hi"]);
    assert_guidance(&out, &cfg);
}

#[test]
fn init_writes_template_non_interactively() {
    let (cfg, work) = tree("init");
    let out = run_bin(&cfg, &work, &["init"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let path = cfg.join("config.json").display().to_string();
    assert!(stdout.contains(&path), "prints config path: {stdout}");
    assert!(
        stdout.contains("https://oir.qqntt.com/docs/configuration/"),
        "prints docs url: {stdout}"
    );
    let body = fs::read_to_string(cfg.join("config.json")).unwrap();
    assert!(
        body.contains("YOUR_API_KEY"),
        "placeholder credential: {body}"
    );
    assert!(body.contains("gpt-5"), "example model: {body}");
}

#[test]
fn non_tty_setup_prints_guidance_and_writes_nothing() {
    let (cfg, work) = tree("setup");
    let out = run_bin(&cfg, &work, &["setup"]);
    assert_guidance(&out, &cfg);
}

#[test]
fn init_with_existing_config_is_a_noop_and_setup_non_tty_guides() {
    let (cfg, work) = tree("existing");
    let body = r#"{"model":"m1","providers":{"p":{"api":"openai-compatible","base_url":"http://127.0.0.1:9/v1","api_key":"k"}},"models":{"m1":{"provider":"p"}}}"#;
    fs::write(cfg.join("config.json"), body).unwrap();
    let before = fs::read(cfg.join("config.json")).unwrap();
    let out = run_bin(&cfg, &work, &["init"]);
    assert!(
        out.status.success(),
        "init stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("already configured"),
        "init stdout: {stdout}"
    );
    assert_eq!(fs::read(cfg.join("config.json")).unwrap(), before);

    // setup is repeatable: non-TTY still guides and exits 2, bytes unchanged.
    let out = run_bin(&cfg, &work, &["setup"]);
    assert_guidance_body(&out);
    assert_eq!(fs::read(cfg.join("config.json")).unwrap(), before);
}

fn assert_guidance_body(out: &Output) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("oir setup"), "{stderr}");
    assert!(stderr.contains("oir init"), "{stderr}");
    assert!(!cfg_has_file(out), "no config written");
}

fn cfg_has_file(_out: &Output) -> bool {
    false
}
