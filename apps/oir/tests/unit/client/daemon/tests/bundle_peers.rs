//! Peer-template cache fingerprint tests (split for the 300-line gate).
use super::*;
#[test]
fn config_cache_rebuilds_on_uppercase_md_peer_template_change() {
    let (cfg_dir, work, env) = fixture("peersupper", "true");
    let path = cfg_dir.join("peers").join("deep.MD");
    write_template(&path, &peer_template_text("upper"));
    let shared = Shared::default();
    assert_rebuilds_on_template_edit(
        &shared,
        &work,
        &env,
        &path,
        "upper",
        &peer_template_text("upper v2"),
        "upper v2",
        |cfg| {
            cfg.peer_templates
                .iter()
                .find(|t| t.name == "deep")
                .map_or_default(|t| t.description.clone())
        },
    );
}
#[cfg(unix)]
#[test]
fn config_cache_rebuilds_on_dangling_peer_symlink_change() {
    let (cfg_dir, work, env) = fixture("peersdangle", "true");
    let shared = Shared::default();
    let cfg1 = load_ok(&shared, &work, &env);
    assert!(cfg1.peer_templates.is_empty());
    // A dangling symlink is a template entry (it loads as an error), so
    // the fingerprint must change even though metadata() fails.
    let project_peers = work.join(".oir").join("peers");
    std::fs::create_dir_all(&project_peers).unwrap();
    std::os::unix::fs::symlink(cfg_dir.join("missing.md"), project_peers.join("ghost.md")).unwrap();
    let cfg2 = load_ok(&shared, &work, &env);
    let __a = !Arc::ptr_eq(&cfg1, &cfg2);
    assert!(__a, "dangling symlink must rebuild the cached Config");
    assert_eq!(cfg2.peer_errors.len(), 1);
    assert_eq!(cfg2.peer_errors[0].name, "ghost");
}
#[cfg(unix)]
#[test]
fn config_cache_rebuilds_on_symlinked_peer_template_target_change() {
    let (cfg_dir, work, env) = fixture("peerslink", "true");
    let peers = cfg_dir.join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let target = cfg_dir.join("shared-template.md");
    write_template(&target, &peer_template_text("linked v1"));
    std::os::unix::fs::symlink(&target, peers.join("linked.md")).unwrap();
    let shared = Shared::default();
    let desc = |cfg: &Config, name: &str| {
        cfg.peer_templates
            .iter()
            .find(|t| t.name == name)
            .map_or_default(|t| t.description.clone())
    };
    let cfg1 = load_ok(&shared, &work, &env);
    assert_eq!(desc(&cfg1, "linked"), "linked v1");
    write_template(&target, &peer_template_text("linked v2"));
    let cfg2 = load_ok(&shared, &work, &env);
    let __a = !Arc::ptr_eq(&cfg1, &cfg2);
    assert!(__a, "symlink target edit must rebuild the cached Config");
    assert_eq!(desc(&cfg2, "linked"), "linked v2");
}
