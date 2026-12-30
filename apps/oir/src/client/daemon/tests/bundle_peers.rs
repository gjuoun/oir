//! Peer-template cache fingerprint tests (split for the 300-line gate).

use super::*;

#[test]
fn config_cache_rebuilds_on_uppercase_md_peer_template_change() {
    let (cfg_dir, work, env) = fixture("peersupper", "true");
    let peers = cfg_dir.join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let path = peers.join("deep.MD");
    std::fs::write(
        &path,
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: upper\nmodel: m/one\n---\nYou review.\n",
    )
    .unwrap();
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(cfg1.peer_templates.iter().any(|t| t.name == "deep"));
    std::fs::write(
        &path,
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: upper v2\nmodel: m/one\n---\nYou review.\n",
    )
    .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "uppercase .MD peer template edit must rebuild the cached Config"
    );
    let t = cfg2
        .peer_templates
        .iter()
        .find(|t| t.name == "deep")
        .unwrap();
    assert_eq!(t.description, "upper v2");
}

#[cfg(unix)]
#[test]
fn config_cache_rebuilds_on_dangling_peer_symlink_change() {
    let (cfg_dir, work, env) = fixture("peersdangle", "true");
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(cfg1.peer_templates.is_empty());
    // A dangling symlink is a template entry (it loads as an error), so
    // the fingerprint must change even though metadata() fails.
    let project_peers = work.join(".oir").join("peers");
    std::fs::create_dir_all(&project_peers).unwrap();
    std::os::unix::fs::symlink(cfg_dir.join("missing.md"), project_peers.join("ghost.md")).unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "dangling symlink must rebuild the cached Config"
    );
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
    std::fs::write(
        &target,
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: linked v1\nmodel: m/one\n---\nYou review.\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&target, peers.join("linked.md")).unwrap();
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert_eq!(
        cfg1.peer_templates
            .iter()
            .find(|t| t.name == "linked")
            .unwrap()
            .description,
        "linked v1"
    );
    std::fs::write(
        &target,
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: linked v2\nmodel: m/one\n---\nYou review.\n",
    )
    .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "symlink target edit must rebuild the cached Config"
    );
    assert_eq!(
        cfg2.peer_templates
            .iter()
            .find(|t| t.name == "linked")
            .unwrap()
            .description,
        "linked v2"
    );
}
