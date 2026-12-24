use std::fs;

use serde_json::json;

use super::{TempDir, check, make_ctx};
use crate::kernel::gate::paths::{canonical_path, is_protected};
use crate::kernel::types::{Decision, PermissionMode, ToolClass};

#[test]
fn gate_auto_reviews_oir_config_component() {
    let tmp = TempDir::new("auto-dot-oir");
    let ctx = make_ctx(tmp.path(), PermissionMode::Auto);
    let verdict = check(
        &ctx,
        ToolClass::Write,
        "write",
        &json!({ "path": ".oir/config.json" }),
    );
    assert_eq!(verdict.decision, Decision::Review, "{}", verdict.reason);
}

#[test]
fn gate_auto_reviews_home_config_oir() {
    let tmp = TempDir::new("auto-home-config-oir");
    let ctx = make_ctx(tmp.path(), PermissionMode::Auto);
    let cfg = ctx.home.join(".config/oir/config.json");
    let verdict = check(
        &ctx,
        ToolClass::Write,
        "write",
        &json!({ "path": cfg.to_string_lossy() }),
    );
    assert_eq!(verdict.decision, Decision::Review, "{}", verdict.reason);
    let ordinary = check(
        &ctx,
        ToolClass::Write,
        "write",
        &json!({ "path": "ordinary.txt" }),
    );
    assert_eq!(ordinary.decision, Decision::Allow, "{}", ordinary.reason);
}

#[test]
fn gate_auto_reviews_env_config_dir() {
    let tmp = TempDir::new("auto-env-config-dir");
    let root = tmp.path();
    let cfg_dir = root.join("custom-oir-config");
    fs::create_dir_all(&cfg_dir).unwrap();
    let ctx = make_ctx(root, PermissionMode::Auto).with_config_dir(&cfg_dir);
    let target = canonical_path(&ctx.cwd, &ctx.home, cfg_dir.join("config.json"));
    let verdict = check(
        &ctx,
        ToolClass::Write,
        "write",
        &json!({ "path": target.to_string_lossy() }),
    );
    assert_eq!(verdict.decision, Decision::Review, "{}", verdict.reason);
}

#[test]
fn protected_covers_oir_components_and_home_config() {
    let home = std::path::Path::new("/home/u");
    assert!(is_protected(
        home,
        std::path::Path::new("/home/u/.config/oi/config.json")
    ));
    assert!(is_protected(
        home,
        std::path::Path::new("/home/u/.config/oir/config.json")
    ));
    assert!(is_protected(
        home,
        std::path::Path::new("/w/.oir/config.json")
    ));
    assert!(is_protected(
        home,
        std::path::Path::new("/w/.oi/config.json")
    ));
    assert!(!is_protected(home, std::path::Path::new("/w/ordinary.txt")));
}
