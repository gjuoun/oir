use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

mod protected;
use super::check::check;
use super::ctx::GateCtx;
use super::paths::{canonical_path, has_path_prefix};
use crate::kernel::rules::{Effect, Rules, parse};
use crate::kernel::types::{Decision, PermissionMode, ToolClass};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(case: &str) -> Self {
        let path = std::env::temp_dir().join(format!("oir-gate-{}-{case}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn make_ctx(root: &Path, mode: PermissionMode) -> GateCtx {
    let home_raw = root.join("home");
    let cwd_raw = root.join("work");
    fs::create_dir_all(&home_raw).unwrap();
    fs::create_dir_all(&cwd_raw).unwrap();
    let home = canonical_path(&cwd_raw, &home_raw, &home_raw);
    let cwd = canonical_path(&cwd_raw, &home, &cwd_raw);
    GateCtx {
        write_roots: vec![cwd.clone()],
        cwd,
        home,
        mode,
        rules: Rules::default(),
        config_dir: None,
    }
}

#[test]
fn gate_read_only_denies_write() {
    let tmp = TempDir::new("read-only-write");
    let ctx = make_ctx(tmp.path(), PermissionMode::ReadOnly);
    let input = json!({ "path": "blocked.txt" });
    let verdict = check(&ctx, ToolClass::Write, "write", &input);
    assert_eq!(verdict.decision, Decision::Deny);
    assert!(
        verdict.reason.contains("read-only"),
        "reason: {}",
        verdict.reason
    );
    assert!(!ctx.cwd.join("blocked.txt").exists());
}

#[test]
fn gate_read_only_denies_shell() {
    let tmp = TempDir::new("read-only-shell");
    let ctx = make_ctx(tmp.path(), PermissionMode::ReadOnly);
    let input = json!({ "command": "touch should-not-exist" });
    let verdict = check(&ctx, ToolClass::Shell, "bash", &input);
    assert_eq!(verdict.decision, Decision::Deny);
    assert!(
        verdict.reason.contains("read-only"),
        "reason: {}",
        verdict.reason
    );
    assert!(!ctx.cwd.join("should-not-exist").exists());
}

#[test]
fn gate_write_outside_roots_asks() {
    let tmp = TempDir::new("write-outside");
    let root = tmp.path();
    let outside_raw = root.join("outside");
    fs::create_dir_all(&outside_raw).unwrap();
    let ctx = make_ctx(root, PermissionMode::Ask);
    let outside = canonical_path(&ctx.cwd, &ctx.home, &outside_raw);
    let outside_file = outside.join("escape.txt");
    let direct = check(
        &ctx,
        ToolClass::Write,
        "write",
        &json!({ "path": outside_file.to_string_lossy().into_owned() }),
    );
    assert_eq!(direct.decision, Decision::Ask);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = ctx.cwd.join("link");
        symlink(&outside, &link).unwrap();
        let via_link = check(
            &ctx,
            ToolClass::Write,
            "write",
            &json!({ "path": "link/escape.txt" }),
        );
        assert_eq!(via_link.decision, Decision::Ask);
        let resolved = canonical_path(&ctx.cwd, &ctx.home, Path::new("link/escape.txt"));
        assert!(!has_path_prefix(&resolved, &ctx.cwd));
        assert!(has_path_prefix(&resolved, &outside));

        let auto_ctx = make_ctx(root, PermissionMode::Auto);
        let via_link_auto = check(
            &auto_ctx,
            ToolClass::Write,
            "write",
            &json!({ "path": "link/escape.txt" }),
        );
        assert_eq!(via_link_auto.decision, Decision::Review);
    }
}

#[test]
fn gate_yolo_allows_shell_but_deny_rule_wins() {
    let tmp = TempDir::new("yolo-shell");
    let mut ctx = make_ctx(tmp.path(), PermissionMode::Yolo);
    ctx.rules
        .add(parse(Effect::Allow, "bash(git status *)").unwrap());
    ctx.rules
        .add(parse(Effect::Deny, "bash(rm -rf *)").unwrap());

    let allowed = check(
        &ctx,
        ToolClass::Shell,
        "bash",
        &json!({ "command": "git status" }),
    );
    assert_eq!(allowed.decision, Decision::Allow);

    let denied = check(
        &ctx,
        ToolClass::Shell,
        "bash",
        &json!({ "command": "rm -rf /tmp/x" }),
    );
    assert_eq!(denied.decision, Decision::Deny);
    assert_eq!(denied.reason, "denied by permission rule bash(rm -rf *)");
}

#[test]
fn gate_ask_mode_asks_for_shell() {
    let tmp = TempDir::new("ask-shell");
    let mut ctx = make_ctx(tmp.path(), PermissionMode::Ask);
    let forced = check(&ctx, ToolClass::Shell, "bash", &json!({ "command": "ls" }));
    assert_eq!(forced.decision, Decision::Ask);
    assert!(
        forced.suggest.iter().any(|rule| rule == "bash(ls *)"),
        "suggest: {:?}",
        forced.suggest
    );

    ctx.rules
        .add(parse(Effect::Allow, "bash(git status *)").unwrap());
    let allowed = check(
        &ctx,
        ToolClass::Shell,
        "bash",
        &json!({ "command": "git status" }),
    );
    assert_eq!(allowed.decision, Decision::Allow);
}

#[test]
fn gate_read_allow_rule_skips_ask() {
    let tmp = TempDir::new("read-allow-rule");
    let mut ctx = make_ctx(tmp.path(), PermissionMode::Ask);
    let default_read = check(
        &ctx,
        ToolClass::Read,
        "read",
        &json!({ "path": "src/lib.rs" }),
    );
    assert_eq!(default_read.decision, Decision::Allow);

    ctx.rules.add(parse(Effect::Deny, "read(.env)").unwrap());
    let denied = check(&ctx, ToolClass::Read, "read", &json!({ "path": ".env" }));
    assert_eq!(denied.decision, Decision::Deny);
    assert_eq!(denied.reason, "denied by permission rule read(.env)");
}

#[test]
fn gate_net_read_only_stays_ask() {
    let tmp = TempDir::new("net-read-only");
    let mut ctx = make_ctx(tmp.path(), PermissionMode::ReadOnly);
    ctx.rules
        .add(parse(Effect::Allow, "web_fetch(domain:docs.rs)").unwrap());
    let verdict = check(
        &ctx,
        ToolClass::Net,
        "web_fetch",
        &json!({ "url": "https://docs.rs/x" }),
    );
    assert_eq!(verdict.decision, Decision::Ask);
    assert!(
        verdict
            .suggest
            .iter()
            .any(|rule| rule == "web_fetch(domain:docs.rs)"),
        "suggest: {:?}",
        verdict.suggest
    );
}

#[test]
fn config_bind_write_roots() {
    let tmp = TempDir::new("config-write-roots");
    let root = tmp.path();
    let outside_raw = root.join("outside");
    fs::create_dir_all(&outside_raw).unwrap();
    let ctx = make_ctx(root, PermissionMode::Auto);
    let outside = canonical_path(&ctx.cwd, &ctx.home, &outside_raw);
    let outside_file = outside.join("allowed.txt");
    let write_outside = json!({ "path": outside_file.to_string_lossy().into_owned() });

    let blocked = check(&ctx, ToolClass::Write, "write", &write_outside);
    assert_eq!(blocked.decision, Decision::Review, "{}", blocked.reason);

    let with_root =
        make_ctx(root, PermissionMode::Auto).with_write_roots(std::slice::from_ref(&outside));
    let allowed = check(&with_root, ToolClass::Write, "write", &write_outside);
    assert_eq!(allowed.decision, Decision::Allow, "{}", allowed.reason);

    let inside_cwd = check(
        &with_root,
        ToolClass::Write,
        "write",
        &json!({ "path": "inside.txt" }),
    );
    assert_eq!(
        inside_cwd.decision,
        Decision::Allow,
        "{}",
        inside_cwd.reason
    );
}

#[test]
fn gate_auto_allows_workspace_edit() {
    let tmp = TempDir::new("auto-workspace");
    let ctx = make_ctx(tmp.path(), PermissionMode::Auto);
    let verdict = check(
        &ctx,
        ToolClass::Write,
        "edit",
        &json!({ "path": "src/a.rs" }),
    );
    assert_eq!(verdict.decision, Decision::Allow);
}

#[test]
fn gate_auto_reviews_protected_edit() {
    let tmp = TempDir::new("auto-protected");
    let ctx = make_ctx(tmp.path(), PermissionMode::Auto);
    let verdict = check(
        &ctx,
        ToolClass::Write,
        "edit",
        &json!({ "path": ".git/config" }),
    );
    assert_eq!(verdict.decision, Decision::Review);
}

#[test]
fn gate_auto_ignores_broad_shell_allow_rule() {
    let tmp = TempDir::new("auto-broad-shell");
    let mut ctx = make_ctx(tmp.path(), PermissionMode::Auto);
    ctx.rules
        .add(parse(Effect::Allow, "bash(python *)").unwrap());

    let reviewed = check(
        &ctx,
        ToolClass::Shell,
        "bash",
        &json!({ "command": "python -c 'print(1)'" }),
    );
    assert_eq!(reviewed.decision, Decision::Review);

    ctx.mode = PermissionMode::Ask;
    let allowed = check(
        &ctx,
        ToolClass::Shell,
        "bash",
        &json!({ "command": "python -c 'print(1)'" }),
    );
    assert_eq!(allowed.decision, Decision::Allow);
}
