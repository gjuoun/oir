#![cfg(unix)]

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;

use serde_json::{Value, json};

use super::super::host_kiro_fs::cleanup_dirs;
use super::install;
use crate::client::daemon::test_support::TempTree;

fn server() -> Value {
    json!({
        "command": "/fake/oir",
        "args": ["mcp-serve"],
        "env": { "OIR_HOST_TOKEN": "tok", "OIR_HOST_SESSION": "sid-1" },
    })
}

fn mcp_path(cwd: &Path) -> std::path::PathBuf {
    cwd.join(".kiro/settings/mcp.json")
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777
}

fn temp_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.contains(".tmp-"))
                .collect()
        },
    )
}

#[test]
fn install_errors_when_cwd_missing_without_creating_it() {
    let tree = TempTree::new("oir-host-kiro-fs", "nocwd");
    let cwd = tree.work().join("missing-cwd");
    let err = install(&cwd, server()).err().expect("cwd missing fails");
    assert!(err.contains("does not exist"), "{err}");
    assert!(!cwd.exists(), "cwd must not be created");
}

#[test]
fn install_refuses_symlinked_kiro_and_settings_dirs() {
    let tree = TempTree::new("oir-host-kiro-fs", "symdir");
    let cwd = tree.work();
    let outside = tree.home().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    symlink(&outside, cwd.join(".kiro")).unwrap();
    let err = install(cwd, server()).err().expect("symlink .kiro fails");
    assert!(err.contains("symlink"), "{err}");
    assert!(!outside.join("settings/mcp.json").exists());
    std::fs::remove_file(cwd.join(".kiro")).unwrap();
    std::fs::create_dir_all(cwd.join(".kiro")).unwrap();
    let outside2 = tree.home().join("outside2");
    std::fs::create_dir_all(&outside2).unwrap();
    symlink(&outside2, cwd.join(".kiro/settings")).unwrap();
    let err = install(cwd, server())
        .err()
        .expect("symlink settings fails");
    assert!(err.contains("symlink"), "{err}");
    assert!(!outside2.join("mcp.json").exists());
}

#[test]
fn install_refuses_symlinked_mcp_json_including_dangling() {
    let tree = TempTree::new("oir-host-kiro-fs", "symfile");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let dangling = tree.home().join("never-created.json");
    symlink(&dangling, &path).unwrap();
    let err = install(cwd, server())
        .err()
        .expect("dangling symlink fails");
    assert!(err.contains("symlink"), "{err}");
    assert!(!dangling.exists(), "target must not be created");
    std::fs::remove_file(&path).unwrap();
    let target = tree.home().join("secret.json");
    std::fs::write(&target, "{\"keep\":true}\n").unwrap();
    symlink(&target, &path).unwrap();
    let err = install(cwd, server()).err().expect("symlink fails");
    assert!(err.contains("symlink"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "{\"keep\":true}\n"
    );
}

#[test]
fn install_refuses_fifo_and_oversized_mcp_json() {
    let tree = TempTree::new("oir-host-kiro-fs", "special");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let err = install(cwd, server()).err().expect("FIFO fails");
    assert!(err.contains("not a regular file"), "{err}");
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, vec![b' '; 1024 * 1024 + 1]).unwrap();
    let err = install(cwd, server()).err().expect("oversized fails");
    assert!(err.contains("exceeds"), "{err}");
    // Failure released the cwd key: a valid file installs now.
    std::fs::write(&path, "{}\n").unwrap();
    let _guard = install(cwd, server()).expect("install after fix");
}

#[test]
fn install_rejects_non_object_json_and_handles_null_servers() {
    let tree = TempTree::new("oir-host-kiro-fs", "json");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "[]\n").unwrap();
    let err = install(cwd, server()).err().expect("array root fails");
    assert!(err.contains("not a JSON object"), "{err}");
    std::fs::write(&path, "{\"mcpServers\":[]}\n").unwrap();
    let err = install(cwd, server()).err().expect("array servers fails");
    assert!(err.contains("not an object"), "{err}");
    let original = "{\"mcpServers\":null}\n";
    std::fs::write(&path, original).unwrap();
    {
        let _guard = install(cwd, server()).expect("null servers replaced");
        let during: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(during["mcpServers"]["oir"]["command"], "/fake/oir");
        assert_eq!(temp_names(path.parent().unwrap()), Vec::<String>::new());
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn install_sets_private_modes_and_restores_existing_mode() {
    let tree = TempTree::new("oir-host-kiro-fs", "modes");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    {
        let _guard = install(cwd, server()).expect("install new");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&cwd.join(".kiro")), 0o700);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(temp_names(path.parent().unwrap()), Vec::<String>::new());
    }
    assert!(!path.exists());
    assert!(!cwd.join(".kiro").exists());
    let original = b"{\"custom\":1}\n";
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, original).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    {
        let _guard = install(cwd, server()).expect("install existing");
        assert_eq!(mode(&path), 0o600);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(mode(&path), 0o640);
}

#[test]
fn cleanup_dirs_removes_only_directories_this_run_created() {
    let tree = TempTree::new("oir-host-kiro-fs", "cleanup");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    cleanup_dirs(&path, false, false);
    assert!(!cwd.join(".kiro").exists());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    cleanup_dirs(&path, true, true);
    assert!(cwd.join(".kiro/settings").is_dir());
    cleanup_dirs(&path, false, true);
    assert!(!cwd.join(".kiro/settings").exists());
    assert!(cwd.join(".kiro").is_dir());
}
